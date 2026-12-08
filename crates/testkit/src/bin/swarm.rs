//! The fight swarm: waves of bots that fight one boss on a running server while the server's load is recorded
//! (`docs/spec/toolkit/swarm.md`).
//!
//! ```text
//! cargo run --release -p testkit --bin swarm -- --login 127.0.0.1:4000 --token-file play.toml \
//!     --wave 50 --every 60s --csv swarm.csv
//! ```
//!
//! It creates the accounts `bot0001`… in the server's database when they are missing (as `server account create`
//! does), logs each bot in through the real login and channel (each from its own loopback address), creates its
//! character when the account has none, enters the world, sets it up over MCP (`player.level`, `skill.learn all`,
//! gear with rarity and upgrade, a shell and runes on the weapon, buff cards), teleports it next to the target and
//! fights: the basic attack and the other skills at their cooldowns (`u_s`). The target is a monster spawned with
//! `monster.spawn` at the anchor player (`Admin`); when it dies, another one is spawned. Every second a line of
//! measurements goes to standard output and to the CSV. Ctrl-C stops it; a summary follows.
//!
//! With `--targets` it is the boss benchmark instead (spec §5): bosses at given cells, each bot a geared, buffed
//! swordsman, archer or mage transformed with its class's specialist card, assigned to a boss per wave, fighting with
//! its card's skills and walking around the boss between its attacks at a pace the walk checks accept.
//!
//! The MCP token is read from the configuration file (`[control] token`) or `NOSVIBE_CONTROL_TOKEN`, the database URL
//! from `--database-url`, `NOSVIBE_DATABASE_URL` or the file's `[database] url`; neither is ever printed.

use content::{CellPos, Content, SkillKind, SkillTarget};
use control::client::McpClient;
use control::http::Token;
use ids::{MapId, SkillVnum};
use persistence::{
    AccountStatus, ClientPasswordDigest, CredentialHasher, Database, DatabaseConfig, HasherConfig, LoginName,
    NewAccount, Role,
};
use serde_json::{Map, Value, json};
use std::fmt::Write as _;
use std::io::Write as _;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use testkit::client::{self, ChannelClient, ClientError};
use testkit::fight::{self, Aim, Draws, FightSkill, Place, Rotation, Seen, SkillUse, WalkPacer};
use tokio::sync::{Semaphore, mpsc, watch};

const USAGE: &str = "\
usage: swarm --token-file <server config> [options]
  --login <addr>          the server's login (default 127.0.0.1:4000)
  --mcp <addr>            MCP (default: the file's [control] mcp_bind)
  --token-file <file>     the server's configuration: [control] token (or NOSVIBE_CONTROL_TOKEN), mcp_bind,
                          [database] url
  --database-url <url>    where to create the bots' accounts (default NOSVIBE_DATABASE_URL, else the file's)
  --server-pid <pid>      the server process (default: the one listening on the login port)
  --channel <n>           the channel the bots enter (default 1)
  --wave <n>              bots per wave (default 50)
  --per-boss <n>          bots a boss gets before the next boss gets the next ones (default: --wave)
  --spread <n>            how far around its boss a bot stands and strolls (default 2)
  --mcp-parallel <n>      MCP calls at once (default 4; the server takes [control] max_connections, default 8)
  --every <duration>      time between waves (default 60s)
  --max <n>               bots in all (default: no limit; waves until Ctrl-C)
  --duration <duration>   stop after this long (default: until Ctrl-C)
  --first <n>             the first bot's number (default 1: bot0001)
  --password <text>       the bots' password (default swarmbot)
  --anchor <name>         the player the target is spawned at (default Admin)
  --monster <vnum>        the target (default 2305; the benchmark's 282, Mother Cuby)
  --level <n> --job <n>   the bots' levels (default 99 and 20)
  --weapon <vnum> --secondary <vnum> --armor <vnum>   gear (default 66, 67, 133; 0 for none)
  --rarity <n> --upgrade <n>                          gear rarity and upgrade (default 7 and 10)
  --buff <card>           a buff card, repeatable (default 116 and 72)
  --skill <vnum:cast:cooldown[:cast time]>  a skill of the rotation, repeatable, the basic attack first
  --sp <vnum> --sp-upgrade <n>   a specialist card each bot wears and transforms with (default none; upgrade 0)
  --partner <vnum> --pet <vnum>  a partner and a pet each bot gets in its team; they attack the target (`suctl`)
                          (default 200:0:6:2 202:2:100:4 205:5:150:4); vnums of 200 and 201 need no learning
  --csv <file>            the measurements as CSV
  --ramp <duration>       wait between two bots' logins (default 50ms)
  --same-address          every bot from 127.0.0.1 (default: one loopback address per bot)
  --keep-metrics          read `metrics` since the start (default: `metrics.reset` every second)
  --workers <n>           the swarm's runtime threads (default 4)
the boss benchmark (spec §5):
  --targets <places>      bosses at `map:x,y;map:x,y;…`, or `@<file>` (one or more per line, `#` comments)
  --channels <list>       the channels the bosses stand on, `1,2` (default: --channel); every place on each
  --content <folder>      the server's content (the skills, the maps' cells, the tattoos)
  --seed <n>              the draws: classes' buffs, tattoos, walks (default 1)
  --hero <n>              hero level (default 60)
  --sp-level <n>          the card's level (default 99; --sp-upgrade defaults to 15 here)
  --stroll <duration>     the least pause between two walks around the boss, drawn up to twice it (default 2s);
                          0 for no walks
  --spawner <prefix>      the accounts that spawn the bosses, one per boss (default swarmspawn: swarmspawnb1, …)
  --buff <card>           here the pool each bot draws 1 to all of (default 72 138 139 155 153 67 91 89 134 157)
durations: 500ms, 10s, 2m";

/// The swarm's settings.
#[derive(Clone, Debug)]
struct Args {
    login: SocketAddr,
    mcp: SocketAddr,
    token: String,
    database_url: Option<String>,
    server_pid: Option<u32>,
    channel: u8,
    wave: usize,
    /// Bots per boss before the next boss gets the next ones (default: the wave).
    per_boss: Option<usize>,
    /// MCP calls the swarm runs at once.
    mcp_parallel: usize,
    /// How far around its boss a bot stands and strolls, cells on each axis.
    spread: u16,
    every: Duration,
    max: Option<usize>,
    duration: Option<Duration>,
    first: usize,
    password: String,
    anchor: String,
    monster: u32,
    level: u32,
    job: u32,
    gear: Gear,
    buffs: Vec<u32>,
    skills: Vec<FightSkill>,
    /// A specialist card to wear and transform with, and its upgrade.
    sp: Option<(u32, u32)>,
    /// Companions to give each bot: a partner's and a pet's monster.
    partner: Option<u32>,
    pet: Option<u32>,
    csv: Option<PathBuf>,
    ramp: Duration,
    own_address: bool,
    reset_metrics: bool,
    workers: usize,
    /// The boss benchmark: the bosses' places (empty: the single target at the anchor).
    targets: Vec<Place>,
    /// The channels the bosses stand on (the bots of a boss enter its channel).
    channels: Vec<u8>,
    content: Option<PathBuf>,
    seed: u64,
    hero: u32,
    sp_level: u32,
    /// The least pause between two walks around the boss (`None`: no walks).
    stroll: Option<Duration>,
    spawner: String,
}

#[derive(Clone, Debug)]
struct Gear {
    weapon: u32,
    secondary: u32,
    armor: u32,
    rarity: i32,
    upgrade: u32,
}

fn duration(text: &str) -> Result<Duration, String> {
    let (number, unit) = text
        .find(|c: char| !c.is_ascii_digit())
        .map_or((text, "s"), |at| text.split_at(at));
    let value: u64 = number.parse().map_err(|e| format!("`{text}`: {e}"))?;
    match unit {
        "ms" => Ok(Duration::from_millis(value)),
        "s" => Ok(Duration::from_secs(value)),
        "m" => Ok(Duration::from_secs(value * 60)),
        _ => Err(format!("`{text}`: the unit is ms, s or m")),
    }
}

fn parse() -> Result<Args, String> {
    let mut args = std::env::args().skip(1);
    let mut login: SocketAddr = "127.0.0.1:4000".parse().map_err(|_| "login")?;
    let (mut mcp, mut token_file, mut database_url, mut server_pid) = (None, None, None, None);
    let (mut channel, mut wave, mut every, mut max, mut run_for) = (1, 50, Duration::from_secs(60), None, None);
    let (mut first, mut password, mut anchor) = (1, "swarmbot".to_owned(), "Admin".to_owned());
    let (mut monster, mut level, mut job) = (None, 99, 20);
    let mut gear = Gear {
        weapon: 66,
        secondary: 67,
        armor: 133,
        rarity: 7,
        upgrade: 10,
    };
    let (mut buffs, mut skills) = (Vec::new(), Vec::new());
    let (mut sp, mut sp_upgrade, mut partner, mut pet) = (None, 0, None, None);
    let (mut csv, mut ramp, mut own_address, mut reset_metrics) = (None, Duration::from_millis(50), true, true);
    let (mut workers, mut targets, mut channels, mut content) = (4, Vec::new(), Vec::new(), None);
    let (mut seed, mut hero, mut sp_level, mut stroll) = (1, 60, 99, Duration::from_secs(2));
    let mut spawner = "swarmspawn".to_owned();
    let (mut per_boss, mut mcp_parallel, mut spread) = (None, 4, 2u16);
    let mut sp_upgrade_given = false;
    while let Some(flag) = args.next() {
        let mut value = || args.next().ok_or_else(|| format!("{flag} needs a value"));
        let number = |text: String| -> Result<u64, String> { text.parse().map_err(|e| format!("{flag}: {e}")) };
        match flag.as_str() {
            "--login" => login = value()?.parse().map_err(|e| format!("--login: {e}"))?,
            "--mcp" => mcp = Some(value()?.parse().map_err(|e| format!("--mcp: {e}"))?),
            "--token-file" => token_file = Some(PathBuf::from(value()?)),
            "--database-url" => database_url = Some(value()?),
            "--server-pid" => server_pid = Some(u32::try_from(number(value()?)?).map_err(|e| e.to_string())?),
            "--channel" => channel = u8::try_from(number(value()?)?).map_err(|e| e.to_string())?,
            "--wave" => wave = usize::try_from(number(value()?)?).map_err(|e| e.to_string())?,
            "--per-boss" => per_boss = Some(usize::try_from(number(value()?)?).map_err(|e| e.to_string())?),
            "--spread" => {
                spread = u16::try_from(number(value()?)?)
                    .map_err(|e| e.to_string())?
                    .clamp(1, 20)
            }
            "--mcp-parallel" => mcp_parallel = usize::try_from(number(value()?)?).map_err(|e| e.to_string())?.max(1),
            "--every" => every = duration(&value()?)?,
            "--max" => max = Some(usize::try_from(number(value()?)?).map_err(|e| e.to_string())?),
            "--duration" => run_for = Some(duration(&value()?)?),
            "--first" => first = usize::try_from(number(value()?)?).map_err(|e| e.to_string())?,
            "--password" => password = value()?,
            "--anchor" => anchor = value()?,
            "--monster" => monster = Some(u32::try_from(number(value()?)?).map_err(|e| e.to_string())?),
            "--level" => level = u32::try_from(number(value()?)?).map_err(|e| e.to_string())?,
            "--job" => job = u32::try_from(number(value()?)?).map_err(|e| e.to_string())?,
            "--weapon" => gear.weapon = u32::try_from(number(value()?)?).map_err(|e| e.to_string())?,
            "--secondary" => gear.secondary = u32::try_from(number(value()?)?).map_err(|e| e.to_string())?,
            "--armor" => gear.armor = u32::try_from(number(value()?)?).map_err(|e| e.to_string())?,
            "--rarity" => gear.rarity = value()?.parse().map_err(|e| format!("--rarity: {e}"))?,
            "--upgrade" => gear.upgrade = u32::try_from(number(value()?)?).map_err(|e| e.to_string())?,
            "--buff" => buffs.push(u32::try_from(number(value()?)?).map_err(|e| e.to_string())?),
            "--skill" => skills.push(FightSkill::parse(&value()?)?),
            "--sp" => sp = Some(u32::try_from(number(value()?)?).map_err(|e| e.to_string())?),
            "--sp-upgrade" => {
                sp_upgrade = u32::try_from(number(value()?)?).map_err(|e| e.to_string())?;
                sp_upgrade_given = true;
            }
            "--partner" => partner = Some(u32::try_from(number(value()?)?).map_err(|e| e.to_string())?),
            "--pet" => pet = Some(u32::try_from(number(value()?)?).map_err(|e| e.to_string())?),
            "--csv" => csv = Some(PathBuf::from(value()?)),
            "--ramp" => ramp = duration(&value()?)?,
            "--same-address" => own_address = false,
            "--keep-metrics" => reset_metrics = false,
            "--workers" => workers = usize::try_from(number(value()?)?).map_err(|e| e.to_string())?.max(1),
            "--targets" => {
                let text = value()?;
                let text = match text.strip_prefix('@') {
                    Some(path) => std::fs::read_to_string(path).map_err(|e| format!("--targets {path}: {e}"))?,
                    None => text,
                };
                targets = fight::parse_places(&text).map_err(|e| format!("--targets: {e}"))?;
            }
            "--channels" => {
                for part in value()?.split(',') {
                    channels.push(part.trim().parse::<u8>().map_err(|e| format!("--channels: {e}"))?);
                }
            }
            "--content" => content = Some(PathBuf::from(value()?)),
            "--seed" => seed = number(value()?)?,
            "--hero" => hero = u32::try_from(number(value()?)?).map_err(|e| e.to_string())?,
            "--sp-level" => sp_level = u32::try_from(number(value()?)?).map_err(|e| e.to_string())?,
            "--stroll" => stroll = duration(&value()?)?,
            "--spawner" => spawner = value()?,
            "--help" | "-h" => return Err(String::new()),
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    let bench = !targets.is_empty();
    if buffs.is_empty() {
        buffs = if bench { BENCH_BUFFS.to_vec() } else { vec![116, 72] };
    }
    if bench && content.is_none() {
        return Err("--targets needs --content (the skills, the cells, the tattoos)".into());
    }
    // Caligor at the anchor; Mother Cuby for the benchmark (owner, 2026-12-08).
    let monster = monster.unwrap_or(if bench { 282 } else { 2305 });
    if bench && !sp_upgrade_given {
        sp_upgrade = 15;
    }
    if channels.is_empty() {
        channels.push(channel);
    }
    if skills.is_empty() {
        skills = ["200:0:6:2", "202:2:100:4", "205:5:150:4"]
            .iter()
            .map(|text| FightSkill::parse(text))
            .collect::<Result<_, _>>()?;
    }
    if wave == 0 {
        return Err("--wave must be at least 1".into());
    }
    let file = match &token_file {
        Some(path) => std::fs::read_to_string(path).map_err(|e| format!("--token-file {}: {e}", path.display()))?,
        None => String::new(),
    };
    let token = std::env::var("NOSVIBE_CONTROL_TOKEN")
        .ok()
        .or_else(|| fight::config_value(&file, "control", "token"))
        .ok_or("no MCP token: give --token-file with [control] token, or set NOSVIBE_CONTROL_TOKEN")?;
    let mcp = match mcp {
        Some(mcp) => mcp,
        None => fight::config_value(&file, "control", "mcp_bind")
            .ok_or("no MCP address: give --mcp or a --token-file with [control] mcp_bind")?
            .parse()
            .map_err(|e| format!("[control] mcp_bind: {e}"))?,
    };
    let database_url = database_url
        .or_else(|| std::env::var("NOSVIBE_DATABASE_URL").ok())
        .or_else(|| fight::config_value(&file, "database", "url"));
    Ok(Args {
        login,
        mcp,
        token,
        database_url,
        server_pid,
        channel,
        wave,
        per_boss,
        mcp_parallel,
        spread,
        every,
        max,
        duration: run_for,
        first,
        password,
        anchor,
        monster,
        level,
        job,
        gear,
        buffs,
        skills,
        sp: sp.map(|vnum| (vnum, sp_upgrade)),
        partner,
        pet,
        csv,
        ramp,
        own_address,
        reset_metrics,
        workers,
        targets,
        channels,
        content,
        seed,
        hero,
        sp_level,
        stroll: (!stroll.is_zero()).then_some(stroll),
        spawner,
    })
}

/// The buff cards the benchmark's bots draw from by default (owner, 2026-12-08).
const BENCH_BUFFS: [u32; 10] = [72, 138, 139, 155, 153, 67, 91, 89, 134, 157];

/// A class's kit in the boss benchmark: its weapons (owner, 2026-12-08), an armour and a specialist card of the
/// full content for it.
#[derive(Clone, Copy, Debug)]
struct Kit {
    class: &'static str,
    weapon: u32,
    secondary: u32,
    armor: u32,
    card: u32,
}

/// Swordsman, archer, mage: bot `n` takes kit `n % 3`. Armours: the content's class armours of the highest level
/// (97: Stygian Armour, Joseon Naval Armour, Robe of Avalon); cards: the level-60 card of each class (Gladiator,
/// Fire Cannoneer, Volcano).
const KITS: [Kit; 3] = [
    Kit {
        class: "swordsman",
        weapon: 4449,
        secondary: 4465,
        armor: 8829,
        card: 4500,
    },
    Kit {
        class: "archer",
        weapon: 4452,
        secondary: 4468,
        armor: 8831,
        card: 4501,
    },
    Kit {
        class: "mage",
        weapon: 4455,
        secondary: 4471,
        armor: 8833,
        card: 4502,
    },
];

/// The card's spent points set on every bot (attack, defence, element, HP): unchecked against its free points
/// (`sp.set`), a strong card.
const SP_POINTS: [u32; 4] = [100, 100, 100, 100];

/// The pools a transformed bot draws from (the content's `[points]` maxima): it stays transformed.
const SP_POOLS: (u32, u32) = (10_000, 1_000_000);

/// The monster the bots fight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    id: u64,
    map: u16,
    x: u16,
    y: u16,
}

/// A boss the bots fight: where it stands and its current monster.
#[derive(Debug)]
struct Boss {
    channel: u8,
    /// Its place; `None`: spawned at the anchor player.
    place: Option<Place>,
    current: Mutex<Option<Target>>,
    /// A bot was given to it: keep it alive.
    wanted: AtomicBool,
    /// Its bots in the world.
    bots: AtomicU64,
    kills: AtomicU64,
    /// Its HP in percent at its last hit (101: none yet).
    hp: AtomicU64,
}

impl Boss {
    fn new(channel: u8, place: Option<Place>) -> Self {
        Self {
            channel,
            place,
            current: Mutex::new(None),
            wanted: AtomicBool::new(false),
            bots: AtomicU64::new(0),
            kills: AtomicU64::new(0),
            hp: AtomicU64::new(101),
        }
    }

    fn current(&self) -> Option<Target> {
        *self.current.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn describe(&self) -> String {
        match self.place {
            Some(p) => format!("channel {} map {} ({}, {})", self.channel, p.map, p.x, p.y),
            None => format!("channel {} at the anchor", self.channel),
        }
    }
}

/// What the bots did, counted across them.
#[derive(Debug, Default)]
struct Counters {
    online: AtomicU64,
    fighting: AtomicU64,
    entered: AtomicU64,
    failed: AtomicU64,
    lost: AtomicU64,
    hits_sent: AtomicU64,
    /// The `suctl` orders the bots sent their mates.
    mate_orders: AtomicU64,
    received: AtomicU64,
    landed: AtomicU64,
    damage: AtomicU64,
    refused: AtomicU64,
    bot_deaths: AtomicU64,
    kills: AtomicU64,
    setup_warnings: AtomicU64,
    /// Walks sent, and walks the server refused (a `tp` putting the bot elsewhere within 3 s of its walk).
    walks: AtomicU64,
    walks_refused: AtomicU64,
    /// The longest a bot woke after it meant to (its next use was due), in µs, since the last reading.
    lag_max_us: AtomicU64,
}

struct Shared {
    args: Args,
    mcp: McpClient,
    /// At most this many MCP calls at once (the server takes 8 connections by default).
    mcp_gate: Semaphore,
    bosses: Vec<Boss>,
    /// Bosses seen dying (the boss and the monster's client ID), for the keeper.
    deaths: mpsc::UnboundedSender<(usize, u64)>,
    /// The spawners' characters by boss (the boss benchmark): one per boss, standing on its map.
    spawners: Mutex<Vec<(usize, String)>>,
    /// The content (the boss benchmark).
    content: Option<Arc<Content>>,
    stop: watch::Receiver<bool>,
    counters: Counters,
    started: Instant,
}

impl Shared {
    fn bench(&self) -> bool {
        !self.args.targets.is_empty()
    }

    fn stopping(&self) -> bool {
        *self.stop.borrow()
    }

    /// Runs an MCP command; its JSON answer, or the error's text. At most a few at once (`mcp_gate`).
    async fn call(self: &Arc<Self>, command: &'static str, args: Value) -> Result<Value, String> {
        let _permit = self.mcp_gate.acquire().await.map_err(|e| e.to_string())?;
        self.call_now(command, args).await
    }

    /// Runs an MCP command at once, not queued behind the bots' setups (the measurements: their time is the
    /// server's).
    async fn call_now(self: &Arc<Self>, command: &'static str, args: Value) -> Result<Value, String> {
        let shared = Arc::clone(self);
        let Value::Object(args) = args else {
            return Err("arguments must be an object".into());
        };
        tokio::task::spawn_blocking(move || {
            let answer = shared.mcp.call(command, args).map_err(|e| format!("{command}: {e}"))?;
            if answer.is_error {
                return Err(format!("{command}: {}", answer.text));
            }
            serde_json::from_str(&answer.text).map_err(|e| format!("{command}: {e}"))
        })
        .await
        .map_err(|e| e.to_string())?
    }
}

/// Creates the bots' accounts that are missing; their names.
async fn accounts(args: &Args, from: usize, count: usize) -> Result<Vec<String>, String> {
    let names: Vec<String> = (from..from + count).map(|n| format!("bot{n:04}")).collect();
    create_accounts(args, names, Role::Player).await
}

/// Creates the accounts of `names` that are missing, with `role`; the names.
async fn create_accounts(args: &Args, names: Vec<String>, role: Role) -> Result<Vec<String>, String> {
    let Some(url) = &args.database_url else {
        return Ok(names);
    };
    let database = Database::connect(&DatabaseConfig::new(url.clone()))
        .await
        .map_err(|e| format!("connecting to the database: {e}"))?;
    let repos = database.repositories();
    let mut credential = None;
    let mut created = 0;
    let mut result = Ok(());
    for name in &names {
        let login = LoginName::new(name).map_err(|e| format!("{name}: {e}"))?;
        match repos.accounts.find_by_login(&login).await {
            Ok(Some(_)) => continue,
            Ok(None) => {}
            Err(e) => {
                result = Err(format!("looking up {name}: {e}"));
                break;
            }
        }
        if credential.is_none() {
            let hasher = CredentialHasher::new(HasherConfig::RECOMMENDED).map_err(|e| e.to_string())?;
            let hashed = hasher
                .hash(&ClientPasswordDigest::from_password(&args.password))
                .await
                .map_err(|e| format!("hashing the password: {e}"))?;
            credential = Some(hashed);
        }
        let Some(hashed) = credential.clone() else { continue };
        let account = NewAccount {
            login,
            credential: hashed,
            role,
            status: AccountStatus::Active,
        };
        if let Err(e) = repos.accounts.create_account(account).await {
            result = Err(format!("creating {name}: {e}"));
            break;
        }
        created += 1;
    }
    database.close().await;
    result?;
    if created > 0 {
        println!("# created {created} account(s)");
    }
    Ok(names)
}

/// A bot in the world: its connection and what it knows of itself.
struct Bot {
    client: ChannelClient,
    number: usize,
    name: String,
    character: u64,
    map: u16,
    cell: (u16, u16),
    speed: u8,
    /// Its team members on its map, by client ID (read from their `in 2`; cleared at each map join).
    mates: Vec<u64>,
    /// The boss it fights (an index of `Shared::bosses`).
    boss: usize,
    /// The skills of its last `ski`.
    ski: Vec<u32>,
    /// A `ski` came since the rotation was last built.
    ski_changed: bool,
    /// Its last walk: when, for telling a refusal (`tp`) from a teleport.
    walked_at: Option<(Instant, (u16, u16))>,
    /// What its setup gave it (the benchmark), printed once it fights.
    note: String,
    /// Its form (`c_mode 1 <its id> <morph> …`): above 0 while transformed.
    morph: u32,
    /// The last `msg` it was sent (why a transformation was refused).
    last_msg: String,
    /// The `sl 1` it sent before its form showed.
    sl_sent: u32,
    /// Lines read and not yet added to the shared count.
    unread: u64,
    /// Dead (`die`, or the revival dialog of a character saved dead) until its `revive`.
    dead: bool,
    /// The revival dialog came (`dlg #revival^0 #revival^1 …`): it answers `revival 1`, the save point.
    revive_asked: bool,
    /// Its own draws (buffs, tattoo, walks).
    draws: Draws,
}

/// Logs a bot in on `channel` and puts it in the world; a character named `name` is made when the account has none.
async fn enter(shared: &Shared, number: usize, account: &str, channel: u8, name: &str) -> Result<Bot, String> {
    let args = &shared.args;
    let source = args.own_address.then(|| fight::source_ip(number));
    let fail = |what: &'static str| move |e: ClientError| format!("{what}: {e}");
    let line = client::password_login(account, &args.password, None);
    let granted = client::login_from(args.login, &line, source)
        .await
        .map_err(fail("login"))?
        .granted()
        .map_err(fail("login"))?;
    let listed = granted
        .channels
        .iter()
        .find(|listed| listed.channel == channel)
        .ok_or_else(|| format!("no channel {channel} in the server list"))?;
    let addr = SocketAddr::new(args.login.ip(), listed.port);
    let key = granted.key;
    let mut client = ChannelClient::connect_from(
        addr,
        source,
        &key.get().to_string(),
        key,
        &[account, &args.password],
        granted.region,
    )
    .await
    .map_err(fail("channel"))?;
    let mut list = client.character_list().await.map_err(fail("character list"))?;
    if list.is_empty() {
        client
            .send(&format!("Char_NEW {name} 0 0 0 0"))
            .await
            .map_err(fail("create"))?;
        list = client.character_list().await.map_err(fail("create"))?;
    }
    let first = list.first().ok_or("no character after the creation")?;
    // `clist <slot> <name> …`
    let name = first
        .split(' ')
        .nth(2)
        .ok_or("a character list line without a name")?
        .to_owned();
    client.enter_world(0).await.map_err(fail("select"))?;
    let at = client
        .wait_for("at", Duration::from_secs(15))
        .await
        .map_err(fail("game_start"))?;
    let words: Vec<u64> = at.split(' ').skip(1).take(4).filter_map(|w| w.parse().ok()).collect();
    let [character, map, x, y] = words[..] else {
        return Err(format!("unreadable `at`: {at}"));
    };
    let cond = client
        .wait_for("cond", Duration::from_secs(15))
        .await
        .map_err(fail("game_start"))?;
    let speed = cond.split(' ').nth(5).and_then(|w| w.parse().ok()).unwrap_or(11);
    let narrow = |value: u64| u16::try_from(value).unwrap_or(0);
    Ok(Bot {
        client,
        number,
        name,
        character,
        map: narrow(map),
        cell: (narrow(x), narrow(y)),
        speed,
        mates: Vec::new(),
        boss: 0,
        ski: Vec::new(),
        ski_changed: false,
        walked_at: None,
        note: String::new(),
        morph: 0,
        last_msg: String::new(),
        sl_sent: 0,
        unread: 0,
        dead: false,
        revive_asked: false,
        draws: Draws::for_bot(args.seed, number),
    })
}

/// Answers the revival dialog (`revival 1`: at the save point, at once), as a player would rather than wait out the
/// forced revival (`death.md` §3).
async fn answer_revival(bot: &mut Bot) -> Result<(), ClientError> {
    if std::mem::take(&mut bot.revive_asked) {
        bot.client.send("revival 1").await?;
    }
    Ok(())
}

/// Reads what the server sent until nothing comes for a moment (a bot between two MCP calls keeps reading).
async fn drain(shared: &Shared, bot: &mut Bot) -> Result<(), ClientError> {
    loop {
        match bot.client.recv_within(Duration::from_millis(2)).await {
            Ok(line) => {
                observe(shared, bot, &line);
                answer_revival(bot).await?;
            }
            Err(ClientError::TimedOut) => return Ok(()),
            Err(e) => return Err(e),
        }
    }
}

/// Counts and prints a setup step that failed; the bot goes on.
fn warn(shared: &Shared, name: &str, what: &str) {
    shared.counters.setup_warnings.fetch_add(1, Ordering::Relaxed);
    eprintln!("# {name}: {what}");
}

/// The bot's worn items: (vnum, rarity, upgrade).
async fn worn_items(shared: &Arc<Shared>, bot: &Bot) -> Vec<(u64, i64, u64)> {
    match shared.call("player.items", json!({ "player": bot.name })).await {
        Ok(items) => items["items"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter(|item| item["pocket"] == "worn")
                    .filter_map(|item| {
                        Some((
                            item["vnum"].as_u64()?,
                            item["rarity"].as_i64().unwrap_or(0),
                            item["upgrade"].as_u64().unwrap_or(0),
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Err(e) => {
            warn(shared, &bot.name, &e);
            Vec::new()
        }
    }
}

/// Makes an item at the gear's rarity and upgrade, gives it a random shell (`shell`) and random runes (`runes`), and
/// the bot wears it with the game's own `wear`; nothing when it wears one as asked already.
async fn make_and_wear(
    shared: &Arc<Shared>,
    bot: &mut Bot,
    worn: &[(u64, i64, u64)],
    vnum: u32,
    shell: bool,
    runes: bool,
) -> Result<(), String> {
    let gear = &shared.args.gear;
    // Worn already as asked (a bot of an earlier run): nothing to make. A starting item of the same vnum is not.
    if vnum == 0 || worn.contains(&(u64::from(vnum), i64::from(gear.rarity), u64::from(gear.upgrade))) {
        return Ok(());
    }
    let made = shared
        .call(
            "item.create",
            json!({ "vnum": vnum, "rarity": gear.rarity, "upgrade": gear.upgrade, "player": bot.name }),
        )
        .await;
    let slot = match made {
        Ok(answer) => answer["slot"].as_u64(),
        Err(e) => {
            warn(shared, &bot.name, &e);
            return Ok(());
        }
    };
    let Some(slot) = slot else {
        warn(shared, &bot.name, &format!("item {vnum}: no pocket slot in the answer"));
        return Ok(());
    };
    let steps = [
        (shell, "item.shell", ("action", "random")),
        (runes, "item.runes", ("level", "random")),
    ];
    for (wanted, command, extra) in steps {
        if !wanted {
            continue;
        }
        let mut call = Map::new();
        call.insert("slot".into(), json!(slot.to_string()));
        call.insert(extra.0.into(), json!(extra.1));
        call.insert("player".into(), json!(bot.name));
        if let Err(e) = shared.call(command, Value::Object(call)).await {
            warn(shared, &bot.name, &format!("item {vnum}: {e}"));
        }
    }
    bot.client
        .send(&format!("wear {slot} 0"))
        .await
        .map_err(|e| format!("wear: {e}"))?;
    drain(shared, bot).await.map_err(|e| e.to_string())
}

/// Runs one setup command; a failure is counted and printed.
async fn step(shared: &Arc<Shared>, bot: &Bot, command: &'static str, args: Value) {
    if let Err(e) = shared.call(command, args).await {
        warn(shared, &bot.name, &e);
    }
}

/// Sets a bot up over MCP: levels, skills, gear (worn with the real `wear`), buffs.
async fn setup(shared: &Arc<Shared>, bot: &mut Bot) -> Result<(), String> {
    let args = &shared.args;
    let name = bot.name.clone();
    let level = json!({ "level": args.level, "job": args.job, "player": name });
    step(shared, bot, "player.level", level).await;
    step(shared, bot, "skill.learn", json!({ "skill": "all", "player": name })).await;
    drain(shared, bot).await.map_err(|e| e.to_string())?;
    let worn = worn_items(shared, bot).await;
    let gear = &args.gear;
    for (vnum, weapon) in [(gear.weapon, true), (gear.secondary, false), (gear.armor, false)] {
        make_and_wear(shared, bot, &worn, vnum, weapon, weapon).await?;
    }
    for card in &args.buffs {
        step(
            shared,
            bot,
            "buff.apply",
            json!({ "card": card.to_string(), "player": name }),
        )
        .await;
    }
    drain(shared, bot).await.map_err(|e| e.to_string())?;
    if let Some((vnum, upgrade)) = args.sp {
        let worn = async {
            wear_card(shared, bot, vnum, upgrade).await?;
            transform(shared, bot).await
        };
        if let Err(e) = worn.await {
            warn(shared, &name, &e);
        }
    }
    // A bot of an earlier run keeps its team: a kind already there is not asked again.
    let team: Vec<String> = match shared.call("mate.list", json!({ "player": name })).await {
        Ok(list) => list
            .as_array()
            .into_iter()
            .flatten()
            .filter(|mate| mate["in_team"] == true)
            .filter_map(|mate| mate["kind"].as_str().map(str::to_owned))
            .collect(),
        Err(e) => {
            warn(shared, &name, &e);
            Vec::new()
        }
    };
    for (vnum, kind) in [(args.partner, "partner"), (args.pet, "pet")] {
        let Some(vnum) = vnum else {
            continue;
        };
        if team.iter().any(|k| k == kind) {
            continue;
        }
        let call = json!({ "vnum": vnum, "kind": kind, "where": "team", "player": name });
        step(shared, bot, "mate.add", call).await;
    }
    drain(shared, bot).await.map_err(|e| e.to_string())
}

/// Sets a benchmark bot up (spec §5): its class, levels, skills, its class's gear with shells and runes, its card
/// (level, upgrade, points, perfection, pools) worn and transformed into, then its drawn buffs and a tattoo.
async fn setup_bench(shared: &Arc<Shared>, bot: &mut Bot) -> Result<(), String> {
    let args = &shared.args;
    let name = bot.name.clone();
    let kit = KITS[bot.number % KITS.len()];
    if let Err(e) = revive_first(shared, bot).await {
        warn(shared, &name, &e);
    }
    step(
        shared,
        bot,
        "player.class",
        json!({ "class": kit.class, "player": name }),
    )
    .await;
    let level = json!({ "level": args.level, "job": args.job, "player": name });
    step(shared, bot, "player.level", level).await;
    step(
        shared,
        bot,
        "player.hero_level",
        json!({ "level": args.hero, "player": name }),
    )
    .await;
    step(shared, bot, "skill.learn", json!({ "skill": "all", "player": name })).await;
    drain(shared, bot).await.map_err(|e| e.to_string())?;
    let worn = worn_items(shared, bot).await;
    make_and_wear(shared, bot, &worn, kit.weapon, true, true).await?;
    make_and_wear(shared, bot, &worn, kit.secondary, true, false).await?;
    make_and_wear(shared, bot, &worn, kit.armor, false, false).await?;
    let upgrade = args.sp.map_or(15, |(_, upgrade)| upgrade);
    let has_card = worn
        .iter()
        .any(|&(vnum, _, up)| vnum == u64::from(kit.card) && up == u64::from(upgrade));
    if !has_card && let Err(e) = wear_card(shared, bot, kit.card, upgrade).await {
        warn(shared, &name, &e);
    }
    step(
        shared,
        bot,
        "sp.level",
        json!({ "level": args.sp_level, "player": name }),
    )
    .await;
    let [attack, defence, element, hp] = SP_POINTS;
    let points = json!({
        "what": "points", "value": attack, "defence": defence, "element": element, "hp": hp, "player": name
    });
    step(shared, bot, "sp.set", points).await;
    let perfection = json!({
        "count": 100, "attack": 50, "defence": 50, "element": 50, "hp_mp": 50,
        "fire": 50, "water": 50, "light": 50, "shadow": 50, "player": name
    });
    step(shared, bot, "sp.perfection", perfection).await;
    let pools = json!({ "normal": SP_POOLS.0, "additional": SP_POOLS.1, "player": name });
    step(shared, bot, "sp.points", pools).await;
    if let Err(e) = transform(shared, bot).await {
        warn(shared, &name, &e);
    } else if bot.morph == 0 {
        let why = if bot.last_msg.is_empty() {
            "no answer"
        } else {
            &bot.last_msg
        };
        let dead = if bot.dead { ", dead" } else { "" };
        warn(shared, &name, &format!("not transformed ({why}{dead})"));
    }
    // Full HP and MP (a bot saved dead revived with 1 of each).
    step(shared, bot, "player.heal", json!({ "player": name })).await;
    let buffs = fight::draw_buffs(&mut bot.draws, &args.buffs);
    for card in &buffs {
        let call = json!({ "card": card.to_string(), "player": name });
        step(shared, bot, "buff.apply", call).await;
    }
    let tattoos: Vec<u16> = shared
        .content
        .iter()
        .flat_map(|content| content.tattoos().designs())
        .flat_map(|design| design.skills.iter().map(|skill| skill.get()))
        .collect();
    let tattoo = bot.draws.pick(&tattoos).copied();
    if let Some(skill) = tattoo {
        let call = json!({ "skill": skill.to_string(), "level": 9, "player": name });
        step(shared, bot, "player.tattoo", call).await;
    }
    bot.note = format!(
        "{}, card {} +{upgrade} level {} ({} × sl 1), buffs {buffs:?}, tattoo {}",
        kit.class,
        kit.card,
        args.sp_level,
        bot.sl_sent,
        tattoo.map_or_else(|| "none".to_owned(), |skill| format!("{skill} lv 9"))
    );
    drain(shared, bot).await.map_err(|e| e.to_string())
}

/// Waits up to 10 s for a dead bot's revival (the dialog comes 2 s after its death or its arrival, then it answers
/// `revival 1`).
async fn wait_alive(shared: &Shared, bot: &mut Bot) -> Result<(), String> {
    let waiting = Instant::now();
    while bot.dead && waiting.elapsed() < Duration::from_secs(10) {
        drain(shared, bot).await.map_err(|e| e.to_string())?;
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    if bot.dead {
        return Err("dead: no revival within 10 s".into());
    }
    Ok(())
}

/// A character saved dead arrives dead (`death.md` §1): its setup waits for its revival, or the steps the dead may
/// not take (a transformation) are refused silently.
async fn revive_first(shared: &Arc<Shared>, bot: &mut Bot) -> Result<(), String> {
    let inspect = shared.call("player.inspect", json!({ "player": bot.name })).await?;
    if inspect["hp"].as_u64() == Some(0) {
        bot.dead = true;
        wait_alive(shared, bot).await?;
    }
    Ok(())
}

/// A bot gets a specialist card made at `upgrade` and wears it (`wear`).
async fn wear_card(shared: &Arc<Shared>, bot: &mut Bot, vnum: u32, upgrade: u32) -> Result<(), String> {
    let made = shared
        .call(
            "item.create",
            json!({ "vnum": vnum, "upgrade": upgrade, "player": bot.name }),
        )
        .await?;
    let slot = made["slot"]
        .as_u64()
        .ok_or(format!("card {vnum}: no pocket slot in the answer"))?;
    bot.client
        .send(&format!("wear {slot} 0"))
        .await
        .map_err(|e| format!("wear: {e}"))?;
    drain(shared, bot).await.map_err(|e| e.to_string())
}

/// A bot transforms with its worn card: `sl 0`, the bar, `sl 1`.
async fn transform(shared: &Arc<Shared>, bot: &mut Bot) -> Result<(), String> {
    // The dead cannot transform (`transformation.md` §2, row 2).
    wait_alive(shared, bot).await?;
    bot.client.send("sl 0").await.map_err(|e| format!("sl 0: {e}"))?;
    // The bar (2 s by the reference's rule; `specialists.toml`), read meanwhile.
    let bar = Instant::now();
    while bar.elapsed() < Duration::from_millis(2_100) {
        drain(shared, bot).await.map_err(|e| e.to_string())?;
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // `sl 1` too early for the server's clock is dropped silently and the bar goes on (`transformation.md` §2, row
    // 10): again until the form shows (`c_mode`), at most 4 times.
    for _ in 0..4 {
        bot.sl_sent += 1;
        bot.client.send("sl 1").await.map_err(|e| format!("sl 1: {e}"))?;
        // The transformation's packets (`c_mode`, `ski` among them) come in the next step.
        tokio::time::sleep(Duration::from_millis(400)).await;
        drain(shared, bot).await.map_err(|e| e.to_string())?;
        if bot.morph > 0 {
            break;
        }
    }
    Ok(())
}

/// Puts a bot next to its boss; `false` when there is none yet or the teleport failed.
async fn approach(shared: &Arc<Shared>, bot: &mut Bot) -> bool {
    let Some(target) = shared.bosses[bot.boss].current() else {
        return false;
    };
    // The bot's own cell around the target, then others further out, then the target's own cell: the first walkable.
    let n = bot.number;
    let spread = shared.args.spread;
    let content = shared.content.as_ref();
    let near = |(x, y): (u16, u16)| match content {
        Some(content) => {
            fight::nearest_walkable(x, y, 4, |x, y| walkable(Some(content), target.map, x, y)).unwrap_or((x, y))
        }
        None => (x, y),
    };
    let cells = [
        near(fight::around(target.x, target.y, n, spread)),
        near(fight::around(target.x, target.y, n + 3, spread)),
        fight::around(target.x, target.y, n, 1),
        fight::around(target.x, target.y, n + 5, 1),
        fight::around(target.x, target.y, n + 7, 2),
        (target.x, target.y),
    ];
    let mut last = String::new();
    for (x, y) in cells {
        let call = if bot.map == target.map {
            json!({ "x": x, "y": y, "player": bot.name })
        } else {
            json!({ "map": target.map, "x": x, "y": y, "player": bot.name })
        };
        match shared.call("player.teleport", call).await {
            Ok(answer) => {
                let number = |key: &str| answer[key].as_u64().and_then(|v| u16::try_from(v).ok());
                if let (Some(map), Some(x), Some(y)) = (number("map"), number("x"), number("y")) {
                    bot.map = map;
                    bot.cell = (x, y);
                }
                return true;
            }
            // On the bot's own map by its belief, the cell is checked on the map the server has it on: a bot that is
            // elsewhere (where an earlier run saved it) is moved by map from the next try on.
            // Only when the content calls the cell walkable on the target's map: else it is just a blocked cell, and a
            // move by map would be a whole map join (a burst of every player there) for nothing.
            Err(e)
                if e.contains("not walkable")
                    && bot.map == target.map
                    && walkable(content.map(|c| &**c), target.map, x, y) =>
            {
                bot.map = 0;
                last = e;
            }
            Err(e) if e.contains("not walkable") => last = e,
            Err(e) => {
                last = e;
                break;
            }
        }
    }
    eprintln!("# {}: {last}", bot.name);
    false
}

/// What a bot learns from a line: its own and its boss's places, deaths, hits, its skills and speed.
fn observe(shared: &Shared, bot: &mut Bot, line: &str) {
    let counters = &shared.counters;
    // Counted in batches: one shared counter written for every line of thousands of bots would be contended.
    bot.unread += 1;
    if bot.unread >= 64 {
        counters.received.fetch_add(bot.unread, Ordering::Relaxed);
        bot.unread = 0;
    }
    let header = client::header_of(line);
    match header {
        "at" => {
            let words: Vec<u64> = line.split(' ').skip(1).take(4).filter_map(|w| w.parse().ok()).collect();
            if let [character, map, x, y] = words[..]
                && character == bot.character
            {
                bot.map = u16::try_from(map).unwrap_or(bot.map);
                bot.cell = (u16::try_from(x).unwrap_or(0), u16::try_from(y).unwrap_or(0));
                bot.mates.clear();
            }
            return;
        }
        "ski" => {
            bot.ski = fight::ski_skills(line);
            bot.ski_changed = true;
            return;
        }
        // `cond 1 <id> 0 0 <speed>`: its speed now (a class, a card, a buff).
        "c_mode" => {
            let words: Vec<&str> = line.split(' ').collect();
            if words.get(2).and_then(|w| w.parse::<u64>().ok()) == Some(bot.character) {
                bot.morph = words.get(3).and_then(|w| w.parse().ok()).unwrap_or(0);
            }
            return;
        }
        "msg" => {
            bot.last_msg = line.to_owned();
            return;
        }
        // `stat <hp> …`: 0 HP is dead (a character saved dead arrives so, `death.md` §1).
        "stat" => {
            if line.split(' ').nth(1) == Some("0") {
                bot.dead = true;
            }
            return;
        }
        "dlg" if line.starts_with("dlg #revival^0 #revival^1") => {
            bot.dead = true;
            bot.revive_asked = true;
            return;
        }
        "cond" => {
            let words: Vec<&str> = line.split(' ').collect();
            if words.get(2).and_then(|w| w.parse::<u64>().ok()) == Some(bot.character)
                && let Some(speed) = words.get(5).and_then(|w| w.parse().ok())
            {
                bot.speed = speed;
            }
            return;
        }
        _ => {}
    }
    // Its own mates: `in 2 <vnum> <id> … 3 <owner> …` (owner kind 3 in the 11th field); gone with `out 2 <id>`.
    let words: Vec<&str> = if line.starts_with("in 2 ") || line.starts_with("out 2 ") {
        line.split(' ').collect()
    } else {
        Vec::new()
    };
    match words[..] {
        ["in", "2", _, id, _, _, _, _, _, _, _, "3", owner, ..] if owner.parse() == Ok(bot.character) => {
            if let Ok(id) = id.parse()
                && !bot.mates.contains(&id)
            {
                bot.mates.push(id);
            }
        }
        ["out", "2", id] => {
            if let Ok(id) = id.parse::<u64>() {
                bot.mates.retain(|&mate| mate != id);
            }
        }
        _ => {}
    }
    let boss = &shared.bosses[bot.boss];
    match fight::read_line(line) {
        Seen::At { entity, x, y } => {
            if entity == (1, bot.character) {
                // A refused walk puts the walker back on the cell it left (`tp`, `movement.md` §2.6: the cell the
                // distance was measured from); a revival, a teleport or a push lands elsewhere.
                let refused = bot
                    .walked_at
                    .is_some_and(|(at, from)| at.elapsed() < Duration::from_secs(3) && from == (x, y));
                if header == "tp" && refused && bot.cell != (x, y) {
                    counters.walks_refused.fetch_add(1, Ordering::Relaxed);
                }
                bot.cell = (x, y);
            } else if entity.0 == 3 {
                let mut target = boss.current.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(target) = target.as_mut().filter(|t| t.id == entity.1 && t.map == bot.map) {
                    target.x = x;
                    target.y = y;
                }
            }
        }
        Seen::Died(entity) if entity == (1, bot.character) => bot.dead = true,
        Seen::Revived(entity) if entity == (1, bot.character) => bot.dead = false,
        Seen::Died((3, id)) => {
            if boss.current().is_some_and(|t| t.id == id) {
                let _ = shared.deaths.send((bot.boss, id));
            }
        }
        Seen::Hit {
            caster,
            target,
            hp_percent,
            damage,
        } => {
            if caster == (1, bot.character) && target.0 == 3 {
                counters.landed.fetch_add(1, Ordering::Relaxed);
                counters.damage.fetch_add(damage, Ordering::Relaxed);
                if boss.current().is_some_and(|t| t.id == target.1) {
                    boss.hp.store(u64::from(hp_percent), Ordering::Relaxed);
                }
            }
        }
        Seen::Refused => {
            counters.refused.fetch_add(1, Ordering::Relaxed);
        }
        _ => {}
    }
}

/// One bot from its login to the end: enter, set up, fight.
async fn run_bot(shared: Arc<Shared>, number: usize, account: String, boss: usize) {
    let counters = &shared.counters;
    let channel = shared.bosses[boss].channel;
    let name = format!("Bot{}", account.trim_start_matches("bot"));
    let mut bot = match enter(&shared, number, &account, channel, &name).await {
        Ok(bot) => bot,
        Err(e) => {
            counters.failed.fetch_add(1, Ordering::Relaxed);
            eprintln!("# {account}: {e}");
            return;
        }
    };
    bot.boss = boss;
    counters.entered.fetch_add(1, Ordering::Relaxed);
    counters.online.fetch_add(1, Ordering::Relaxed);
    shared.bosses[boss].bots.fetch_add(1, Ordering::Relaxed);
    let ended = async {
        if shared.bench() {
            setup_bench(&shared, &mut bot).await?;
        } else {
            setup(&shared, &mut bot).await?;
        }
        fight_loop(&shared, &mut bot).await
    }
    .await;
    counters.online.fetch_sub(1, Ordering::Relaxed);
    shared.bosses[boss].bots.fetch_sub(1, Ordering::Relaxed);
    if let Err(e) = ended {
        counters.lost.fetch_add(1, Ordering::Relaxed);
        eprintln!("# {}: {e}", bot.name);
    }
    bot.client.close().await;
}

/// A benchmark bot's rotation from its `ski` (its card's skills while transformed): `None` when it holds no basic
/// attack the swarm can use.
fn rotation_from_ski(content: &Content, ski: &[u32]) -> Option<Vec<FightSkill>> {
    let skills = fight::rotation_of(ski, |vnum| {
        let def = content.skill(SkillVnum::new(u16::try_from(vnum).ok()?))?;
        let aim = match (def.kind, def.target) {
            (SkillKind::Player, SkillTarget::Target | SkillTarget::SelfOrTarget) => Aim::Target,
            (SkillKind::Player, SkillTarget::User) => Aim::Caster,
            _ => Aim::No,
        };
        Some(SkillUse {
            cast: def.cast_id,
            cooldown: u32::from(def.cooldown),
            cast_time: u32::from(def.cast_time),
            aim,
        })
    });
    (!skills.is_empty()).then_some(skills)
}

/// Whether a cell of `map` is walkable by the content (`true` without content: the server decides).
fn walkable(content: Option<&Content>, map: u16, x: u16, y: u16) -> bool {
    content
        .and_then(|content| content.map(MapId::new(map)))
        .is_none_or(|def| def.grid().is_walkable(CellPos::new(x, y)))
}

/// The fight: reads everything, attacks at the rotation's rhythm, walks around the boss (the benchmark) or back in
/// reach, teleports back from afar, waits out its deaths.
async fn fight_loop(shared: &Arc<Shared>, bot: &mut Bot) -> Result<(), String> {
    let counters = &shared.counters;
    let content = shared.content.as_deref();
    let cell_ms = content.map_or(2500, |c| c.world().walk().cell_ms_at_speed_1);
    let clock = Instant::now();
    let mut rotation = Rotation::new(shared.args.skills.clone(), Duration::ZERO);
    if let Some(skills) = content.and_then(|c| rotation_from_ski(c, &bot.ski)) {
        rotation = Rotation::new(skills, Duration::ZERO);
    } else if shared.bench() {
        warn(
            shared,
            &bot.name,
            "no usable basic attack in its skills: the --skill rotation",
        );
    }
    bot.ski_changed = false;
    if shared.bench() {
        let skills: Vec<String> = rotation.skills().iter().map(|skill| skill.vnum.to_string()).collect();
        println!("# {} ready: {}; rotation {}", bot.name, bot.note, skills.join(" "));
    }
    let mut pacer = WalkPacer::default();
    let mut placed_on: Option<u64> = None;
    let mut fighting = false;
    // The mates are ordered next to the target once per placement, then attack every second.
    let mut mates_placed = false;
    let mut mates_next = Duration::ZERO;
    let set_fighting = |on: bool, fighting: &mut bool| {
        if on != *fighting {
            *fighting = on;
            if on {
                counters.fighting.fetch_add(1, Ordering::Relaxed);
            } else {
                counters.fighting.fetch_sub(1, Ordering::Relaxed);
            }
        }
    };
    let result = loop {
        if shared.stopping() {
            break Ok(());
        }
        let now = clock.elapsed();
        let wake = rotation.wake().max(now).min(now + Duration::from_millis(100));
        match bot.client.recv_within(wake - now).await {
            Ok(line) => {
                match fight::read_line(&line) {
                    Seen::Died(entity) if entity == (1, bot.character) => {
                        counters.bot_deaths.fetch_add(1, Ordering::Relaxed);
                    }
                    Seen::Revived(entity) if entity == (1, bot.character) => placed_on = None,
                    Seen::Ready(cast) => rotation.reset(cast, clock.elapsed()),
                    _ => {}
                }
                observe(shared, bot, &line);
                answer_revival(bot).await.map_err(|e| e.to_string())?;
                // A new skill list (transformed, turned back, a card level): the rotation follows it.
                if bot.ski_changed {
                    bot.ski_changed = false;
                    if let Some(skills) = content.and_then(|c| rotation_from_ski(c, &bot.ski)) {
                        rotation = Rotation::new(skills, clock.elapsed());
                    }
                }
                continue;
            }
            Err(ClientError::TimedOut) => {
                // How late the bot woke for what was due.
                let late = clock.elapsed().saturating_sub(wake);
                let late = u64::try_from(late.as_micros()).unwrap_or(u64::MAX);
                counters.lag_max_us.fetch_max(late, Ordering::Relaxed);
            }
            Err(e) => break Err(e.to_string()),
        }
        let Some(target) = shared.bosses[bot.boss].current().filter(|_| !bot.dead) else {
            set_fighting(false, &mut fighting);
            continue;
        };
        // A new target, or too far from it: back next to it (a walk when close, else a teleport).
        let distance = fight::octile(bot.cell, (target.x, target.y));
        if placed_on != Some(target.id) || bot.map != target.map || distance > u32::from(shared.args.spread) + 4 {
            set_fighting(false, &mut fighting);
            if approach(shared, bot).await {
                placed_on = Some(target.id);
                mates_placed = false;
            } else {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            continue;
        }
        let now = clock.elapsed();
        let boss_cell = (target.x, target.y);
        if let Some(pause) = shared.args.stroll {
            // The benchmark: a short walk around the boss now and then, never while a cast lands, never before the
            // last walk ended (the movement budget, `movement.md` §2.7, then owes nothing).
            if pacer.ready(now) && !rotation.casting(now) {
                let step = 3.max(distance + u32::from(shared.args.spread));
                let (map, from) = (bot.map, bot.cell);
                let cell = fight::stroll_cell(&mut bot.draws, boss_cell, from, shared.args.spread, step, |x, y| {
                    walkable(content, map, x, y)
                });
                if let Some((x, y)) = cell {
                    bot.client.walk(x, y, bot.speed).await.map_err(|e| e.to_string())?;
                    let pause_ms = u64::try_from(pause.as_millis()).unwrap_or(u64::MAX);
                    let pause = Duration::from_millis(bot.draws.between(pause_ms, pause_ms.saturating_mul(2)));
                    pacer.walked(now, fight::walk_ms(from, (x, y), bot.speed, cell_ms), pause);
                    bot.cell = (x, y);
                    bot.walked_at = Some((Instant::now(), from));
                    counters.walks.fetch_add(1, Ordering::Relaxed);
                }
            }
        } else if distance > 2 && pacer.ready(now) {
            let (x, y) = fight::around(target.x, target.y, bot.number, 1);
            bot.client.walk(x, y, bot.speed).await.map_err(|e| e.to_string())?;
            pacer.walked(
                now,
                fight::walk_ms(bot.cell, (x, y), bot.speed, cell_ms),
                Duration::ZERO,
            );
            bot.walked_at = Some((Instant::now(), bot.cell));
            bot.cell = (x, y);
            counters.walks.fetch_add(1, Ordering::Relaxed);
        }
        set_fighting(true, &mut fighting);
        if !bot.mates.is_empty() && clock.elapsed() >= mates_next {
            if !mates_placed {
                let mut line = format!("ptctl {} {}", bot.map, bot.mates.len());
                for (n, mate) in bot.mates.iter().enumerate() {
                    let (x, y) = fight::around(target.x, target.y, bot.number + 11 * (n + 1), 1);
                    let _ = write!(line, " {mate} {x} {y}");
                }
                bot.client.send(&line).await.map_err(|e| e.to_string())?;
                mates_placed = true;
            }
            for mate in bot.mates.clone() {
                bot.client
                    .send(&format!("suctl 0 1 {mate} 3 {}", target.id))
                    .await
                    .map_err(|e| e.to_string())?;
                counters.mate_orders.fetch_add(1, Ordering::Relaxed);
            }
            mates_next = clock.elapsed() + Duration::from_secs(1);
        }
        if let Some(skill) = rotation.next(clock.elapsed()) {
            let line = if skill.on_self {
                format!("u_s {} 1 {}", skill.cast, bot.character)
            } else {
                format!("u_s {} 3 {}", skill.cast, target.id)
            };
            bot.client.send(&line).await.map_err(|e| e.to_string())?;
            counters.hits_sent.fetch_add(1, Ordering::Relaxed);
        }
    };
    set_fighting(false, &mut fighting);
    result
}

/// A boss spawner of the benchmark: a game master character per boss, in god mode and invisible, standing on its
/// boss's map (it joins it before the crowd), that the keeper moves to the boss's place to spawn it there
/// (`monster.spawn` places around a player). It reads everything, sends a keep-alive (`pulse`) every 20 s (else the
/// server's idle timeout would close it), and logs in again when its connection ends.
async fn run_spawner(shared: Arc<Shared>, boss: usize) {
    let args = &shared.args;
    let channel = shared.bosses[boss].channel;
    let account = format!("{}b{}", args.spawner, boss + 1);
    if let Err(e) = create_accounts(args, vec![account.clone()], Role::GameMaster).await {
        eprintln!("# spawner {account}: {e}");
        return;
    }
    let number = 60_000 + boss;
    // A spawner that loses its connection (a map join's burst can overflow its output queue) comes back.
    while !shared.stopping() {
        let mut bot = match enter(&shared, number, &account, channel, &format!("SpawnerB{}", boss + 1)).await {
            Ok(bot) => bot,
            Err(e) => {
                eprintln!("# spawner {account}: {e}");
                tokio::time::sleep(Duration::from_secs(5)).await;
                continue;
            }
        };
        for (command, state) in [("player.godmode", "on"), ("player.invisible", "on")] {
            if let Err(e) = shared
                .call(command, json!({ "state": state, "player": bot.name }))
                .await
            {
                eprintln!("# spawner {}: {e}", bot.name);
            }
        }
        // Onto its boss's map at once, before the crowd: later spawns there are a move on the map, not a join.
        if let Some(place) = shared.bosses[boss].place {
            let content = shared.content.as_deref();
            if let Some((x, y)) =
                fight::nearest_walkable(place.x, place.y, 10, |x, y| walkable(content, place.map, x, y))
            {
                let at = json!({ "map": place.map, "x": x, "y": y, "player": bot.name });
                if let Err(e) = shared.call("player.teleport", at).await {
                    eprintln!("# spawner {}: {e}", bot.name);
                }
            }
        }
        println!("# spawner {} for boss {} on channel {channel}", bot.name, boss + 1);
        {
            let mut spawners = shared.spawners.lock().unwrap_or_else(PoisonError::into_inner);
            spawners.retain(|(index, _)| *index != boss);
            spawners.push((boss, bot.name.clone()));
        }
        let mut pulse = Instant::now();
        let mut seconds = 0;
        while !shared.stopping() {
            match bot.client.recv_within(Duration::from_millis(200)).await {
                Ok(_) | Err(ClientError::TimedOut) => {}
                Err(e) => {
                    eprintln!("# spawner {}: {e}", bot.name);
                    break;
                }
            }
            if pulse.elapsed() >= Duration::from_secs(20) {
                seconds += 20;
                pulse = Instant::now();
                if bot.client.send(&format!("pulse {seconds} 0")).await.is_err() {
                    break;
                }
            }
        }
        shared
            .spawners
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .retain(|(index, _)| *index != boss);
        if shared.stopping() {
            bot.client.close().await;
            return;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    }
}

/// Keeps the bosses alive: spawns each one that has bots, and again after each death.
async fn keep_bosses(shared: Arc<Shared>, mut deaths: mpsc::UnboundedReceiver<(usize, u64)>) {
    let args = &shared.args;
    let mut retry = vec![Instant::now(); shared.bosses.len()];
    let mut waited = vec![false; shared.bosses.len()];
    loop {
        if shared.stopping() {
            return;
        }
        for (index, boss) in shared.bosses.iter().enumerate() {
            if !boss.wanted.load(Ordering::Relaxed) || boss.current().is_some() || Instant::now() < retry[index] {
                continue;
            }
            match spawn_boss(&shared, index).await {
                Ok(target) => {
                    println!(
                        "# boss {} (monster {}, vnum {}) at {} map {} ({}, {})",
                        index + 1,
                        target.id,
                        args.monster,
                        boss.describe(),
                        target.map,
                        target.x,
                        target.y
                    );
                    boss.hp.store(100, Ordering::Relaxed);
                    *boss.current.lock().unwrap_or_else(PoisonError::into_inner) = Some(target);
                }
                Err(e) => {
                    if !waited[index] {
                        eprintln!("# no boss {} yet: {e} (retrying every 2 s)", index + 1);
                        waited[index] = true;
                    }
                    retry[index] = Instant::now() + Duration::from_secs(2);
                }
            }
        }
        // Wait for deaths, looking at the stop now and then.
        match tokio::time::timeout(Duration::from_millis(200), deaths.recv()).await {
            Ok(Some((index, id))) => {
                let boss = &shared.bosses[index];
                let mut target = boss.current.lock().unwrap_or_else(PoisonError::into_inner);
                if target.is_some_and(|t| t.id == id) {
                    *target = None;
                    let kills = boss.kills.fetch_add(1, Ordering::Relaxed) + 1;
                    shared.counters.kills.fetch_add(1, Ordering::Relaxed);
                    println!(
                        "# kill {kills} of boss {}: monster {id} died after {:.1} s of the run",
                        index + 1,
                        shared.started.elapsed().as_secs_f64()
                    );
                }
            }
            Ok(None) => return,
            Err(_) => {}
        }
    }
}

/// Spawns a boss: at the anchor player, or (the benchmark) at its place through its channel's spawner.
async fn spawn_boss(shared: &Arc<Shared>, index: usize) -> Result<Target, String> {
    let args = &shared.args;
    let boss = &shared.bosses[index];
    let player = match boss.place {
        None => args.anchor.clone(),
        Some(place) => {
            // A place that is not walkable (a typo, a wall): the nearest cell that is, within 10.
            let content = shared.content.as_deref();
            let (x, y) = fight::nearest_walkable(place.x, place.y, 10, |x, y| walkable(content, place.map, x, y))
                .ok_or(format!("no walkable cell within 10 of ({}, {})", place.x, place.y))?;
            let spawner = shared
                .spawners
                .lock()
                .unwrap_or_else(PoisonError::into_inner)
                .iter()
                .find(|(spawner_of, _)| *spawner_of == index)
                .map(|(_, name)| name.clone())
                .ok_or(format!("no spawner for boss {} yet", index + 1))?;
            let at = json!({ "map": place.map, "x": x, "y": y, "player": spawner });
            shared.call("player.teleport", at).await?;
            spawner
        }
    };
    let answer = shared
        .call(
            "monster.spawn",
            json!({ "vnum": args.monster, "amount": 1, "moves": "no", "player": player }),
        )
        .await?;
    let monster = &answer["monsters"][0];
    let number = |value: &Value| value.as_u64().ok_or_else(|| format!("unexpected answer {answer}"));
    let narrow = |value: u64| u16::try_from(value).map_err(|e| e.to_string());
    Ok(Target {
        id: number(&monster["id"])?,
        map: narrow(number(&answer["map"])?)?,
        x: narrow(number(&monster["x"])?)?,
        y: narrow(number(&monster["y"])?)?,
    })
}

/// One second's line of measurements (then, in the benchmark, three columns per boss).
const COLUMNS: &str = "t_s,bots_online,bots_fighting,bots_entered,bots_failed,bots_lost,hits_sent_ps,hits_landed_ps,\
damage_ps,refused_ps,packets_received_ps,server_packets_ps,bot_deaths,kills,target_hp_pct,server_rss_mb,server_cpu_pct,\
heap_live_mb,step_p50_us,step_p99_us,step_max_us,mcp_ms,walks_ps,walks_refused,bot_lag_max_ms,swarm_cpu_pct,\
machine_cpu_pct";

#[derive(Default)]
struct Totals {
    seconds: u64,
    cpu_sum: f64,
    cpu_max: f64,
    rss_max: f64,
    p99_max: f64,
    hits: u64,
    online_max: u64,
    swarm_cpu_max: f64,
    swarm_cpu_sum: f64,
    lag_max_ms: f64,
}

/// A process's CPU over an interval, in percent of one core; `NaN` without both samples.
fn cpu_percent(now: Option<fight::ProcSample>, before: Option<fight::ProcSample>, elapsed: f64) -> f64 {
    match (now, before) {
        (Some(now), Some(before)) => {
            (now.ticks.saturating_sub(before.ticks)) as f64 / fight::TICKS_PER_SECOND as f64 / elapsed * 100.0
        }
        _ => f64::NAN,
    }
}

fn machine_sample() -> Option<(u64, u64)> {
    fight::machine_ticks(&std::fs::read_to_string("/proc/stat").ok()?)
}

/// Every second: the counters' rates, the server process, `metrics` and `memory`, the swarm's own CPU and the
/// machine's.
async fn measure(shared: Arc<Shared>, pid: Option<u32>) -> Totals {
    let args = &shared.args;
    let mut header = COLUMNS.to_owned();
    if shared.bench() {
        for n in 1..=shared.bosses.len() {
            let _ = write!(header, ",b{n}_bots,b{n}_hp_pct,b{n}_kills");
        }
    }
    let mut csv = args.csv.as_ref().and_then(|path| match std::fs::File::create(path) {
        Ok(mut file) => {
            let _ = writeln!(file, "{header}");
            Some(file)
        }
        Err(e) => {
            eprintln!("# --csv {}: {e}", path.display());
            None
        }
    });
    println!("{header}");
    let counters = &shared.counters;
    let own = std::process::id();
    let mut last = (0, 0, 0, 0, 0, 0u64);
    let mut last_proc = pid.and_then(fight::sample);
    let mut last_own = fight::sample(own);
    let mut last_machine = machine_sample();
    let mut last_time = Instant::now();
    let mut last_packets: Option<u64> = None;
    let mut totals = Totals::default();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.tick().await;
    if args.reset_metrics {
        let _ = shared.call_now("metrics.reset", json!({})).await;
    }
    loop {
        tick.tick().await;
        let now = Instant::now();
        let elapsed = now.duration_since(last_time).as_secs_f64().max(0.001);
        last_time = now;
        let current = (
            counters.hits_sent.load(Ordering::Relaxed),
            counters.landed.load(Ordering::Relaxed),
            counters.damage.load(Ordering::Relaxed),
            counters.refused.load(Ordering::Relaxed),
            counters.received.load(Ordering::Relaxed),
            counters.walks.load(Ordering::Relaxed),
        );
        let rate = |now: u64, before: u64| (now.saturating_sub(before)) as f64 / elapsed;
        let (hits, landed, damage, refused, received, walks) = (
            rate(current.0, last.0),
            rate(current.1, last.1),
            rate(current.2, last.2),
            rate(current.3, last.3),
            rate(current.4, last.4),
            rate(current.5, last.5),
        );
        last = current;
        let sample = pid.and_then(fight::sample);
        let cpu = cpu_percent(sample, last_proc, elapsed);
        let rss = sample.map_or(f64::NAN, |now| now.resident as f64 / 1_048_576.0);
        last_proc = sample;
        let own_sample = fight::sample(own);
        let swarm_cpu = cpu_percent(own_sample, last_own, elapsed);
        last_own = own_sample;
        let machine = machine_sample();
        let machine_cpu = match (machine, last_machine) {
            (Some((busy, total)), Some((busy_before, total_before))) if total > total_before => {
                busy.saturating_sub(busy_before) as f64 / (total - total_before) as f64 * 100.0
            }
            _ => f64::NAN,
        };
        last_machine = machine;
        let lag_ms = counters.lag_max_us.swap(0, Ordering::Relaxed) as f64 / 1000.0;
        let asked = Instant::now();
        let metrics = shared.call_now("metrics", json!({})).await.ok();
        if args.reset_metrics {
            let _ = shared.call_now("metrics.reset", json!({})).await;
        }
        let memory = shared.call_now("memory", json!({})).await.ok();
        let mcp_ms = asked.elapsed().as_secs_f64() * 1000.0;
        let shards = metrics
            .as_ref()
            .and_then(|m| m["shards"].as_array().cloned())
            .unwrap_or_default();
        let worst = |key: &str| {
            shards
                .iter()
                .filter_map(|s| s["steps"][key].as_f64())
                .fold(f64::NAN, f64::max)
                / 1000.0
        };
        let (p50, p99, max) = (worst("p50_ns"), worst("p99_ns"), worst("max_ns"));
        let packets: u64 = shards.iter().filter_map(|s| s["packets"].as_u64()).sum();
        // The shards' packet counters run from their start (`metrics.reset` resets only the step times).
        let before = last_packets.replace(packets).unwrap_or(packets);
        let server_packets = rate(packets, before);
        let heap = memory
            .as_ref()
            .and_then(|m| m["allocator"]["live_bytes"].as_f64())
            .map_or(f64::NAN, |b| b / 1_048_576.0);
        let rss = if rss.is_nan() {
            memory
                .as_ref()
                .and_then(|m| m["resident_bytes"].as_f64())
                .map_or(f64::NAN, |b| b / 1_048_576.0)
        } else {
            rss
        };
        // The lowest HP of the living bosses (101 before the first).
        let target_hp = shared
            .bosses
            .iter()
            .filter(|boss| boss.current().is_some())
            .map(|boss| boss.hp.load(Ordering::Relaxed))
            .min()
            .unwrap_or(101);
        let online = counters.online.load(Ordering::Relaxed);
        let mut line = String::new();
        let _ = write!(
            line,
            "{:.0},{online},{},{},{},{},{hits:.0},{landed:.0},{damage:.0},{refused:.0},{received:.0},{server_packets:.0},{},{},\
             {target_hp},{rss:.1},{cpu:.1},{heap:.1},{p50:.1},{p99:.1},{max:.1},{mcp_ms:.1},{walks:.0},{},{lag_ms:.1},\
             {swarm_cpu:.1},{machine_cpu:.1}",
            shared.started.elapsed().as_secs_f64(),
            counters.fighting.load(Ordering::Relaxed),
            counters.entered.load(Ordering::Relaxed),
            counters.failed.load(Ordering::Relaxed),
            counters.lost.load(Ordering::Relaxed),
            counters.bot_deaths.load(Ordering::Relaxed),
            counters.kills.load(Ordering::Relaxed),
            counters.walks_refused.load(Ordering::Relaxed),
        );
        if shared.bench() {
            for boss in &shared.bosses {
                let hp = if boss.current().is_some() {
                    boss.hp.load(Ordering::Relaxed)
                } else {
                    0
                };
                let _ = write!(
                    line,
                    ",{},{hp},{}",
                    boss.bots.load(Ordering::Relaxed),
                    boss.kills.load(Ordering::Relaxed)
                );
            }
        }
        println!("{line}");
        if let Some(file) = csv.as_mut() {
            let _ = writeln!(file, "{line}");
        }
        totals.seconds += 1;
        if !cpu.is_nan() {
            totals.cpu_sum += cpu;
            totals.cpu_max = totals.cpu_max.max(cpu);
        }
        if !swarm_cpu.is_nan() {
            totals.swarm_cpu_sum += swarm_cpu;
            totals.swarm_cpu_max = totals.swarm_cpu_max.max(swarm_cpu);
        }
        if !rss.is_nan() {
            totals.rss_max = totals.rss_max.max(rss);
        }
        if !p99.is_nan() {
            totals.p99_max = totals.p99_max.max(p99);
        }
        totals.lag_max_ms = totals.lag_max_ms.max(lag_ms);
        totals.hits = current.0;
        totals.online_max = totals.online_max.max(online);
        if shared.stopping() {
            return totals;
        }
    }
}

async fn run(args: Args) -> Result<(), String> {
    let token = Token::new(&args.token).map_err(|_| "the MCP token is not valid (32 to 256 printable characters)")?;
    let mcp = McpClient::new(args.mcp, token, Duration::from_secs(30));
    let pid = args.server_pid.or_else(|| fight::listener_pid(args.login.port()));
    match pid {
        Some(pid) => println!("# server process {pid}"),
        None => println!("# server process not found: CPU from nothing, memory from `memory`"),
    }
    let content = match &args.content {
        Some(folder) => {
            let loading = Instant::now();
            let content = content::load(folder).map_err(|e| format!("--content {}: {e}", folder.display()))?;
            println!("# content loaded in {:.1} s", loading.elapsed().as_secs_f64());
            Some(Arc::new(content))
        }
        None => None,
    };
    // The bosses: every place on each channel, channel by channel; or the one at the anchor.
    let bosses: Vec<Boss> = if args.targets.is_empty() {
        vec![Boss::new(args.channel, None)]
    } else {
        args.channels
            .iter()
            .flat_map(|&channel| args.targets.iter().map(move |&place| Boss::new(channel, Some(place))))
            .collect()
    };
    for (n, boss) in bosses.iter().enumerate().filter(|_| !args.targets.is_empty()) {
        println!("# boss {}: {}", n + 1, boss.describe());
    }
    let (stop_tx, stop) = watch::channel(false);
    let (deaths_tx, deaths) = mpsc::unbounded_channel();
    let shared = Arc::new(Shared {
        args: args.clone(),
        mcp,
        mcp_gate: Semaphore::new(args.mcp_parallel),
        bosses,
        deaths: deaths_tx,
        spawners: Mutex::new(Vec::new()),
        content,
        stop,
        counters: Counters::default(),
        started: Instant::now(),
    });
    // The server must answer before anything starts.
    shared.call("metrics", json!({})).await?;
    if !shared.bench() {
        shared.bosses[0].wanted.store(true, Ordering::Relaxed);
    }

    let stopped = Arc::new(AtomicBool::new(false));
    {
        let stopped = Arc::clone(&stopped);
        tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                stopped.store(true, Ordering::Relaxed);
            }
        });
    }
    let mut spawners = Vec::new();
    if shared.bench() {
        for boss in 0..shared.bosses.len() {
            spawners.push(tokio::spawn(run_spawner(Arc::clone(&shared), boss)));
        }
    }
    let keeper = tokio::spawn(keep_bosses(Arc::clone(&shared), deaths));
    let measurer = tokio::spawn(measure(Arc::clone(&shared), pid));
    let mut bots = Vec::new();
    let mut next = args.first;
    let mut wave_at = Instant::now();
    let deadline = args.duration.map(|d| Instant::now() + d);
    let mut wave_number = 0;
    let mut failure = None;
    loop {
        let over = stopped.load(Ordering::Relaxed) || deadline.is_some_and(|d| Instant::now() >= d);
        if over {
            break;
        }
        let made = next - args.first;
        let room = args
            .max
            .map_or(args.wave, |max| max.saturating_sub(made).min(args.wave));
        if room > 0 && Instant::now() >= wave_at {
            wave_number += 1;
            match accounts(&args, next, room).await {
                Ok(names) => {
                    println!("# wave {wave_number}: {} bot(s) from bot{next:04}", names.len());
                    for (offset, account) in names.into_iter().enumerate() {
                        let number = next + offset;
                        let boss = fight::target_of(
                            number - args.first,
                            args.per_boss.unwrap_or(args.wave),
                            shared.bosses.len(),
                        );
                        shared.bosses[boss].wanted.store(true, Ordering::Relaxed);
                        bots.push(tokio::spawn(run_bot(Arc::clone(&shared), number, account, boss)));
                        tokio::time::sleep(args.ramp).await;
                    }
                    next += room;
                }
                Err(e) => {
                    failure = Some(e);
                    break;
                }
            }
            wave_at += args.every;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    stop_tx.send_replace(true);
    for bot in bots {
        let _ = bot.await;
    }
    for spawner in spawners {
        let _ = spawner.await;
    }
    let _ = keeper.await;
    let totals = measurer.await.unwrap_or_default();
    let c = &shared.counters;
    println!(
        "# summary: {:.0} s, {} bot(s) entered ({} at most at once), {} failed to enter, {} lost; {} hits sent, {} \
         landed, {} refused, {} damage; {} mate orders; {} walks, {} refused; {} bot deaths; {} kill(s); server CPU \
         mean {:.1} % (max {:.1} %), resident at most {:.1} MB, step p99 at most {:.1} µs; swarm CPU mean {:.1} % \
         (max {:.1} %), bot lag at most {:.1} ms",
        shared.started.elapsed().as_secs_f64(),
        c.entered.load(Ordering::Relaxed),
        totals.online_max,
        c.failed.load(Ordering::Relaxed),
        c.lost.load(Ordering::Relaxed),
        totals.hits,
        c.landed.load(Ordering::Relaxed),
        c.refused.load(Ordering::Relaxed),
        c.damage.load(Ordering::Relaxed),
        c.mate_orders.load(Ordering::Relaxed),
        c.walks.load(Ordering::Relaxed),
        c.walks_refused.load(Ordering::Relaxed),
        c.bot_deaths.load(Ordering::Relaxed),
        c.kills.load(Ordering::Relaxed),
        totals.cpu_sum / totals.seconds.max(1) as f64,
        totals.cpu_max,
        totals.rss_max,
        totals.p99_max,
        totals.swarm_cpu_sum / totals.seconds.max(1) as f64,
        totals.swarm_cpu_max,
        totals.lag_max_ms,
    );
    if shared.bench() {
        for (n, boss) in shared.bosses.iter().enumerate() {
            println!(
                "# boss {} ({}): {} kill(s)",
                n + 1,
                boss.describe(),
                boss.kills.load(Ordering::Relaxed)
            );
        }
    }
    if c.setup_warnings.load(Ordering::Relaxed) > 0 {
        println!(
            "# {} setup step(s) failed (see the lines above)",
            c.setup_warnings.load(Ordering::Relaxed)
        );
    }
    failure.map_or(Ok(()), Err)
}

fn main() -> ExitCode {
    let args = match parse() {
        Ok(args) => args,
        Err(error) => {
            if !error.is_empty() {
                eprintln!("{error}");
            }
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    let runtime = match tokio::runtime::Builder::new_multi_thread()
        .worker_threads(args.workers)
        .enable_all()
        .build()
    {
        Ok(runtime) => runtime,
        Err(error) => {
            eprintln!("no runtime: {error}");
            return ExitCode::FAILURE;
        }
    };
    match runtime.block_on(run(args)) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("swarm: {error}");
            ExitCode::FAILURE
        }
    }
}
