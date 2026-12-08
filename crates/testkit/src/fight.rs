//! The pure parts of the fight swarm (`src/bin/swarm.rs`, `docs/spec/toolkit/swarm.md`): the bots' skill rotation,
//! the lines they read, their source addresses, the server's configuration values and its process figures from
//! `/proc`; for the boss benchmark (§5 of the spec), the targets, the bots' assignment to them, the seeded draws
//! and the walks' pacing.

use content::CellPos;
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
    /// Aimed at its caster (`u_s <cast> 1 <its character>`: a buff, or an area around it) rather than the target.
    pub on_self: bool,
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
            on_self: false,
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

    /// Its skills, the basic attack first.
    #[must_use]
    pub fn skills(&self) -> &[FightSkill] {
        &self.skills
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

    /// Whether a cast is still landing at `now` (no use, and no walk, before it ends).
    #[must_use]
    pub fn casting(&self, now: Duration) -> bool {
        now < self.free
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
    // Most lines are none of these (a crowded map's `in`, `mv`, `st`, …): no parsing for them, and none on the heap
    // for the others (a bot reads every line of its map).
    if !matches!(header, "die" | "revive" | "su" | "mv" | "tp" | "sr" | "cancel") {
        return Seen::Other;
    }
    let mut numbers = [-1i64; 14];
    for (slot, word) in numbers.iter_mut().zip(words) {
        *slot = word.parse().unwrap_or(-1);
    }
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

/// The machine's busy and total clock ticks over every core, from a `/proc/stat` text (its `cpu` line: user, nice,
/// system, idle, iowait, irq, softirq, steal; idle and iowait are not busy).
#[must_use]
pub fn machine_ticks(stat: &str) -> Option<(u64, u64)> {
    let line = stat.lines().find(|line| line.starts_with("cpu "))?;
    let values: Vec<u64> = line
        .split_whitespace()
        .skip(1)
        .take(8)
        .map(str::parse)
        .collect::<Result<_, _>>()
        .ok()?;
    let total: u64 = values.iter().sum();
    let idle = values.get(3)? + values.get(4).copied().unwrap_or(0);
    Some((total - idle, total))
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

/// A boss's place: a map and a cell (`--targets`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// The map.
    pub map: u16,
    /// Column.
    pub x: u16,
    /// Row.
    pub y: u16,
}

/// Reads `<map>:<x>,<y>` places separated by `;` or line ends (a `--targets` value, or a file's text); `#` starts a
/// comment to the line's end, blank entries are skipped.
///
/// # Errors
/// A message naming the entry that does not read, or no place at all.
pub fn parse_places(text: &str) -> Result<Vec<Place>, String> {
    let mut places = Vec::new();
    for line in text.lines() {
        let line = line.split('#').next().unwrap_or("");
        for entry in line.split(';').map(str::trim).filter(|entry| !entry.is_empty()) {
            let bad = |what: &str| format!("`{entry}`: {what} (map:x,y)");
            let (map, cell) = entry.split_once(':').ok_or_else(|| bad("no map"))?;
            let (x, y) = cell.split_once(',').ok_or_else(|| bad("no cell"))?;
            let number = |text: &str, what: &str| text.trim().parse::<u16>().map_err(|e| bad(&format!("{what}: {e}")));
            places.push(Place {
                map: number(map, "map")?,
                x: number(x, "x")?,
                y: number(y, "y")?,
            });
        }
    }
    if places.is_empty() {
        return Err("no target place".into());
    }
    Ok(places)
}

/// The target of the bot `index` places into the run (from 0): `per_target` bots each, the first block on the first
/// target, the next on the second, round the targets again after the last (with a wave of `per_target` bots: wave 1
/// on target 1, …, wave `targets + 1` on target 1 again).
#[must_use]
pub fn target_of(index: usize, per_target: usize, targets: usize) -> usize {
    (index / per_target.max(1)) % targets.max(1)
}

/// A small seeded generator (SplitMix64): the swarm's draws are the same for a seed, whatever the order the bots
/// run in (each bot has its own, [`Draws::for_bot`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draws(u64);

impl Draws {
    /// A generator seeded with `seed`.
    #[must_use]
    pub const fn new(seed: u64) -> Self {
        Self(seed)
    }

    /// Bot `number`'s generator of the run seeded with `seed`.
    #[must_use]
    pub fn for_bot(seed: u64, number: usize) -> Self {
        let mut mixer = Self(seed ^ (number as u64).wrapping_mul(0xD1B5_4A32_D192_ED03));
        Self(mixer.next_u64())
    }

    /// The next 64 bits.
    pub fn next_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// A number in `0..n` (0 when `n` is 0).
    pub fn below(&mut self, n: u64) -> u64 {
        if n == 0 {
            return 0;
        }
        // The multiply-shift reduction: unbiased enough for draws of a few dozen values.
        ((u128::from(self.next_u64()) * u128::from(n)) >> 64) as u64
    }

    /// A number in `low..=high`.
    pub fn between(&mut self, low: u64, high: u64) -> u64 {
        low + self.below(high.saturating_sub(low) + 1)
    }

    /// One of `items`, `None` when empty.
    pub fn pick<'a, T>(&mut self, items: &'a [T]) -> Option<&'a T> {
        items.get(usize::try_from(self.below(items.len() as u64)).ok()?)
    }
}

/// A random number of distinct cards of `cards`, 1 to all of them, in the order drawn (none when `cards` is empty).
pub fn draw_buffs(draws: &mut Draws, cards: &[u32]) -> Vec<u32> {
    let mut pool = cards.to_vec();
    pool.dedup();
    if pool.is_empty() {
        return pool;
    }
    let count = usize::try_from(draws.between(1, pool.len() as u64)).unwrap_or(1);
    // A partial Fisher–Yates shuffle: the first `count` places.
    for at in 0..count {
        let rest = (pool.len() - at) as u64;
        let pick = at + usize::try_from(draws.below(rest)).unwrap_or(0);
        pool.swap(at, pick);
    }
    pool.truncate(count);
    pool
}

/// The skills of a `ski` line (`ski 0 <base> <base 2> [<tattoo>|<level> …] [<skill> …]`): every number after the
/// leading `0`, in order, each once; the tattoos (`<skill>|<level>`) left out.
#[must_use]
pub fn ski_skills(line: &str) -> Vec<u32> {
    let mut skills: Vec<u32> = Vec::new();
    for word in line.split(' ').skip(2) {
        if let Ok(skill) = word.parse::<u32>()
            && !skills.contains(&skill)
        {
            skills.push(skill);
        }
    }
    skills
}

/// What the swarm needs of a skill's definition to use it in a fight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SkillUse {
    /// Its cast ID.
    pub cast: u16,
    /// Its cooldown in tenths of a second.
    pub cooldown: u32,
    /// Its cast time in tenths of a second.
    pub cast_time: u32,
    /// How it is aimed.
    pub aim: Aim,
}

/// How a skill is aimed, for the swarm.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    /// At the target (an entity).
    Target,
    /// At its caster (a buff, an area around it).
    Caster,
    /// Not usable by the swarm: passive, aimed at a cell, or not a player's.
    No,
}

/// The rotation of the skills `ski` lists (`known`), each looked up with `lookup`: the one of cast ID 0 (the basic
/// attack) first, the other usable ones after it by cast ID. Empty when no basic attack is among them.
pub fn rotation_of(known: &[u32], lookup: impl Fn(u32) -> Option<SkillUse>) -> Vec<FightSkill> {
    let mut usable: Vec<FightSkill> = known
        .iter()
        .filter_map(|&vnum| {
            let skill = lookup(vnum)?;
            (skill.aim != Aim::No).then_some(FightSkill {
                vnum,
                cast: skill.cast,
                cooldown: skill.cooldown,
                cast_time: skill.cast_time,
                on_self: skill.aim == Aim::Caster,
            })
        })
        .collect();
    usable.sort_by_key(|skill| (skill.cast, skill.vnum));
    // One skill per cast ID: the client names a skill by it.
    usable.dedup_by_key(|skill| skill.cast);
    match usable.first() {
        Some(first) if first.cast == 0 && !first.on_self => usable,
        _ => Vec::new(),
    }
}

/// A cell to walk to next around the target at `boss`: within `radius` of it on each axis (never its own cell),
/// not the walker's cell `from`, at most `step` cells from it (octile), walkable; `None` after a dozen draws found
/// none.
pub fn stroll_cell(
    draws: &mut Draws,
    boss: (u16, u16),
    from: (u16, u16),
    radius: u16,
    step: u32,
    walkable: impl Fn(u16, u16) -> bool,
) -> Option<(u16, u16)> {
    let side = u64::from(radius) * 2 + 1;
    for _ in 0..12 {
        let dx = u16::try_from(draws.below(side)).unwrap_or(0);
        let dy = u16::try_from(draws.below(side)).unwrap_or(0);
        let x = (boss.0 + dx).checked_sub(radius)?;
        let y = (boss.1 + dy).checked_sub(radius)?;
        let cell = (x, y);
        if cell == boss || cell == from || octile(from, cell) > step || !walkable(x, y) {
            continue;
        }
        return Some(cell);
    }
    None
}

/// How long a walk from `from` to `to` lasts at `speed`, in milliseconds: the server's own measure
/// (`rules::position::walk_duration_ms`, `docs/spec/world/movement.md` §2.5).
#[must_use]
pub fn walk_ms(from: (u16, u16), to: (u16, u16), speed: u8, cell_ms_at_speed_1: u32) -> u64 {
    rules::position::walk_duration_ms(
        CellPos::new(from.0, from.1),
        CellPos::new(to.0, to.1),
        speed,
        cell_ms_at_speed_1,
    )
}

/// When a bot may walk again: never before its last walk ended, plus a pause. A walk that starts only once the one
/// before it ended owes the server nothing from before, so the movement budget (`movement.md` §2.7) never refuses
/// it, whatever the pauses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WalkPacer {
    next: Duration,
}

impl WalkPacer {
    /// Whether a walk may start at `now`.
    #[must_use]
    pub fn ready(self, now: Duration) -> bool {
        now >= self.next
    }

    /// A walk lasting `walk_ms` started at `now`; the next waits for its end and `pause` more.
    pub fn walked(&mut self, now: Duration, walk_ms: u64, pause: Duration) {
        self.next = now + Duration::from_millis(walk_ms) + pause;
    }
}

/// The walkable cell nearest to `(x, y)` (the cell itself when walkable), searched ring by ring out to `radius`
/// cells, each ring row by row; `None` when none is.
pub fn nearest_walkable(x: u16, y: u16, radius: u16, walkable: impl Fn(u16, u16) -> bool) -> Option<(u16, u16)> {
    for ring in 0..=radius {
        let (low_x, low_y) = (x.saturating_sub(ring), y.saturating_sub(ring));
        let (high_x, high_y) = (x.saturating_add(ring), y.saturating_add(ring));
        for cy in low_y..=high_y {
            for cx in low_x..=high_x {
                let on_ring = cx.abs_diff(x) == ring || cy.abs_diff(y) == ring;
                if on_ring && walkable(cx, cy) {
                    return Some((cx, cy));
                }
            }
        }
    }
    None
}
