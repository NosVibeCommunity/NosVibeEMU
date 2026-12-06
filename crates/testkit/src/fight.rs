//! The pure parts of the fight swarm (`src/bin/swarm.rs`, `docs/spec/toolkit/swarm.md`): the bots' skill rotation,
//! the lines they read, their source addresses, the server's configuration values and its process figures from
//! `/proc`.

use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::time::Duration;

/// One skill a bot uses in the fight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FightSkill {
    /// The skill's number (`skill.learn`); 0 for a base skill the class always knows.
    pub vnum: u32,
    /// Its cast ID (`u_s <cast id> …`).
    pub cast: u16,
    /// Its cooldown in tenths of a second (the content's `cooldown`).
    pub cooldown: u32,
    /// Its cast time in tenths of a second (the content's `cast_time`).
    pub cast_time: u32,
}

impl FightSkill {
    /// Reads `vnum:cast:cooldown[:cast_time]` (a `--skill` value; the vnum 0 for a base skill).
    ///
    /// # Errors
    /// A message naming what does not read.
    pub fn parse(text: &str) -> Result<Self, String> {
        let mut parts = text.split(':');
        let mut next = |what: &str| -> Result<u32, String> {
            parts
                .next()
                .ok_or_else(|| format!("`{text}`: no {what} (vnum:cast:cooldown[:cast_time])"))?
                .parse()
                .map_err(|e| format!("`{text}`: {what}: {e}"))
        };
        let vnum = next("vnum")?;
        let cast = u16::try_from(next("cast id")?).map_err(|e| format!("`{text}`: cast id: {e}"))?;
        let cooldown = next("cooldown")?;
        let cast_time = next("cast time").unwrap_or(0);
        Ok(Self {
            vnum,
            cast,
            cooldown,
            cast_time,
        })
    }

    /// The wait after a use before the next use of this skill: its cast and its cooldown, plus a small margin for
    /// the server's map tick (every 100 ms), so a use is not refused as cooling down.
    #[must_use]
    pub fn period(self) -> Duration {
        Duration::from_millis(u64::from(self.cooldown + self.cast_time) * 100 + 150)
    }

    /// The wait after a use before any other use: the cast must have landed (a use while casting is refused).
    #[must_use]
    pub fn busy(self) -> Duration {
        Duration::from_millis(u64::from(self.cast_time) * 100 + 100)
    }
}

/// A bot's skills and when each may be used again: the first skill is the basic attack, used whenever none of the
/// others is ready; the others are used as soon as they are ready, in order.
#[derive(Clone, Debug)]
pub struct Rotation {
    skills: Vec<FightSkill>,
    /// Per skill, the time (from the fight's start) it may be used again.
    ready: Vec<Duration>,
    /// No use before this: the last cast lands.
    free: Duration,
}

impl Rotation {
    /// A rotation of `skills` (the basic attack first), every one ready at `now`.
    #[must_use]
    pub fn new(skills: Vec<FightSkill>, now: Duration) -> Self {
        let ready = vec![now; skills.len()];
        Self {
            skills,
            ready,
            free: now,
        }
    }

    /// The skill to use at `now`, marked used; `None` while casting or when nothing is ready.
    pub fn next(&mut self, now: Duration) -> Option<FightSkill> {
        if now < self.free || self.skills.is_empty() {
            return None;
        }
        // The other skills first, then the basic attack.
        let order = (1..self.skills.len()).chain(std::iter::once(0));
        for index in order {
            if self.ready[index] <= now {
                let skill = self.skills[index];
                self.ready[index] = now + skill.period();
                self.free = now + skill.busy();
                return Some(skill);
            }
        }
        None
    }

    /// The server said the skill of `cast` is ready again (`sr <cast id>`).
    pub fn reset(&mut self, cast: u16, now: Duration) {
        for (skill, ready) in self.skills.iter().zip(&mut self.ready) {
            if skill.cast == cast {
                *ready = (*ready).min(now);
            }
        }
    }

    /// The next time anything may be ready (to sleep until then).
    #[must_use]
    pub fn wake(&self) -> Duration {
        let soonest = self.ready.iter().copied().min().unwrap_or(self.free);
        soonest.max(self.free)
    }
}

/// An entity of a server line: its type (1 a player, 3 a monster) and its ID (a character, or a client ID).
pub type EntityId = (u8, u64);

/// A server line the fight bots act on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Seen {
    /// `die <type> <id> …`: an entity died.
    Died(EntityId),
    /// `revive <type> <id> …`: a player came back.
    Revived(EntityId),
    /// `su <caster> <target> … <alive> <hp %> <damage> …`: a hit landed.
    Hit {
        /// Who hit.
        caster: EntityId,
        /// Whom.
        target: EntityId,
        /// The target's HP in percent after it.
        hp_percent: u8,
        /// The damage shown.
        damage: u64,
    },
    /// `mv <type> <id> <x> <y> …` or `tp <type> <id> <x> <y> …`: an entity stands (or walks to) a cell.
    At {
        /// The entity.
        entity: EntityId,
        /// Column.
        x: u16,
        /// Row.
        y: u16,
    },
    /// `sr <cast id>`: a skill of the reader is ready again.
    Ready(u16),
    /// `cancel …`: a use was refused.
    Refused,
    /// Anything else.
    Other,
}

/// What a server line is, for the fight bots.
#[must_use]
pub fn read_line(line: &str) -> Seen {
    let mut words = line.split(' ');
    let header = words.next().unwrap_or("");
    let numbers: Vec<i64> = words.take(14).map(|word| word.parse().unwrap_or(-1)).collect();
    let at = |index: usize| numbers.get(index).copied().unwrap_or(-1);
    let entity = |index: usize| -> Option<EntityId> {
        Some((u8::try_from(at(index)).ok()?, u64::try_from(at(index + 1)).ok()?))
    };
    let seen = match header {
        "die" => entity(0).map(Seen::Died),
        "revive" => entity(0).map(Seen::Revived),
        // `su` caster(2) target(2) skill cooldown animation effect 0 0 alive hp% damage mode …
        "su" => (|| {
            Some(Seen::Hit {
                caster: entity(0)?,
                target: entity(2)?,
                hp_percent: u8::try_from(at(11)).ok()?,
                damage: u64::try_from(at(12)).ok()?,
            })
        })(),
        "mv" | "tp" => (|| {
            Some(Seen::At {
                entity: entity(0)?,
                x: u16::try_from(at(2)).ok()?,
                y: u16::try_from(at(3)).ok()?,
            })
        })(),
        "sr" => u16::try_from(at(0)).ok().map(Seen::Ready),
        "cancel" => Some(Seen::Refused),
        _ => None,
    };
    seen.unwrap_or(Seen::Other)
}

/// The octile distance the server's range checks use (`docs/spec/combat/skills.md` §3), truncated.
#[must_use]
pub fn octile(a: (u16, u16), b: (u16, u16)) -> u32 {
    let dx = u32::from(a.0.abs_diff(b.0));
    let dy = u32::from(a.1.abs_diff(b.1));
    let (long, short) = if dx > dy { (dx, dy) } else { (dy, dx) };
    // long + (sqrt 2 − 1) × short, in integers.
    long + short * 41 / 100
}

/// The loopback address bot `n` (from 0) connects from: `127.<1 + n / 62 500>.<(n / 250) % 250>.<n % 250 + 1>`, one
/// address per bot (the server's limits per address then count each bot apart).
#[must_use]
pub fn source_ip(n: usize) -> IpAddr {
    let byte = |value: usize| u8::try_from(value).unwrap_or(u8::MAX);
    IpAddr::V4(Ipv4Addr::new(
        127,
        byte(1 + n / 62_500),
        byte((n / 250) % 250),
        byte(n % 250 + 1),
    ))
}

/// A cell `n` places around `(x, y)`, within `radius` on each axis, never the cell itself (bots spread around the
/// target instead of standing on one cell).
#[must_use]
pub fn around(x: u16, y: u16, n: usize, radius: u16) -> (u16, u16) {
    let side = usize::from(radius) * 2 + 1;
    let cells = side * side - 1;
    let mut index = n % cells;
    // Skip the middle cell.
    if index >= cells / 2 {
        index += 1;
    }
    let dx = u16::try_from(index % side).unwrap_or(0);
    let dy = u16::try_from(index / side).unwrap_or(0);
    let shift = |value: u16, delta: u16| (value + delta).saturating_sub(radius);
    (shift(x, dx), shift(y, dy))
}

/// The value of `key` in `[section]` of a TOML text, as a string (quoted or bare); `None` when absent. Only plain
/// `key = value` lines are read: enough for a server configuration's `[control] token`, `mcp_bind` and
/// `[database] url`, without a TOML parser.
#[must_use]
pub fn config_value(text: &str, section: &str, key: &str) -> Option<String> {
    let mut current = String::new();
    for line in text.lines() {
        let line = line.trim();
        if line.starts_with('#') || line.is_empty() {
            continue;
        }
        if let Some(name) = line.strip_prefix('[') {
            current = name.trim_end_matches(']').trim().to_owned();
            continue;
        }
        if current != section {
            continue;
        }
        let Some((name, value)) = line.split_once('=') else {
            continue;
        };
        if name.trim() != key {
            continue;
        }
        let value = value.trim();
        return Some(match value.strip_prefix('"') {
            Some(quoted) => quoted.split('"').next().unwrap_or("").to_owned(),
            None => value.split('#').next().unwrap_or("").trim().to_owned(),
        });
    }
    None
}

/// A process's CPU time and resident size, read once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcSample {
    /// User and system time, in clock ticks.
    pub ticks: u64,
    /// Resident bytes.
    pub resident: u64,
}

/// The clock ticks per second of `/proc/<pid>/stat` (`USER_HZ`: 100 on every Linux architecture this runs on).
pub const TICKS_PER_SECOND: u64 = 100;

/// User plus system time (fields 14 and 15) of a `/proc/<pid>/stat` line, in clock ticks.
#[must_use]
pub fn stat_ticks(stat: &str) -> Option<u64> {
    // The command name (field 2) is in parentheses and may hold spaces: count from after its last `)`.
    let rest = &stat[stat.rfind(')')? + 1..];
    let mut fields = rest.split_whitespace();
    // `rest` starts at field 3; fields 14 and 15 are its 12th and 13th.
    let utime: u64 = fields.nth(11)?.parse().ok()?;
    let stime: u64 = fields.next()?.parse().ok()?;
    Some(utime + stime)
}

/// `VmRSS` of a `/proc/<pid>/status` text, in bytes.
#[must_use]
pub fn status_resident(status: &str) -> Option<u64> {
    let line = status.lines().find(|line| line.starts_with("VmRSS:"))?;
    let kib: u64 = line.split_whitespace().nth(1)?.parse().ok()?;
    Some(kib * 1024)
}

/// Reads a process's [`ProcSample`]; `None` when it is gone.
#[must_use]
pub fn sample(pid: u32) -> Option<ProcSample> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    let status = std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?;
    Some(ProcSample {
        ticks: stat_ticks(&stat)?,
        resident: status_resident(&status)?,
    })
}

/// The socket inodes listening on `port` in a `/proc/net/tcp` or `tcp6` text (state `0A`).
#[must_use]
pub fn listening_inodes(table: &str, port: u16) -> Vec<u64> {
    let wanted = format!(":{port:04X}");
    table
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            let local = fields.get(1)?;
            let state = fields.get(3)?;
            (local.ends_with(&wanted) && *state == "0A").then(|| fields.get(9)?.parse().ok())?
        })
        .collect()
}

/// The process listening on TCP `port`, found through `/proc` (the process must be the caller's user's to see its
/// sockets); `None` when none is found.
#[must_use]
pub fn listener_pid(port: u16) -> Option<u32> {
    let mut inodes = Vec::new();
    for table in ["/proc/net/tcp", "/proc/net/tcp6"] {
        if let Ok(text) = std::fs::read_to_string(table) {
            inodes.extend(listening_inodes(&text, port));
        }
    }
    if inodes.is_empty() {
        return None;
    }
    let wanted: Vec<String> = inodes.iter().map(|inode| format!("socket:[{inode}]")).collect();
    for entry in std::fs::read_dir("/proc").ok()?.flatten() {
        let Some(pid) = entry.file_name().to_str().and_then(|name| name.parse::<u32>().ok()) else {
            continue;
        };
        if holds_socket(&entry.path().join("fd"), &wanted) {
            return Some(pid);
        }
    }
    None
}

fn holds_socket(fds: &Path, wanted: &[String]) -> bool {
    let Ok(entries) = std::fs::read_dir(fds) else {
        return false;
    };
    entries.flatten().any(|fd| {
        std::fs::read_link(fd.path())
            .ok()
            .and_then(|target| target.to_str().map(|t| wanted.iter().any(|w| w == t)))
            .unwrap_or(false)
    })
}
