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
//! The MCP token is read from the configuration file (`[control] token`) or `NOSVIBE_CONTROL_TOKEN`, the database URL
//! from `--database-url`, `NOSVIBE_DATABASE_URL` or the file's `[database] url`; neither is ever printed.

use control::client::McpClient;
use control::http::Token;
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
use testkit::fight::{self, FightSkill, Rotation, Seen};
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
  --every <duration>      time between waves (default 60s)
  --max <n>               bots in all (default: no limit; waves until Ctrl-C)
  --duration <duration>   stop after this long (default: until Ctrl-C)
  --first <n>             the first bot's number (default 1: bot0001)
  --password <text>       the bots' password (default swarmbot)
  --anchor <name>         the player the target is spawned at (default Admin)
  --monster <vnum>        the target (default 2305)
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
    let (mut monster, mut level, mut job) = (2305, 99, 20);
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
            "--every" => every = duration(&value()?)?,
            "--max" => max = Some(usize::try_from(number(value()?)?).map_err(|e| e.to_string())?),
            "--duration" => run_for = Some(duration(&value()?)?),
            "--first" => first = usize::try_from(number(value()?)?).map_err(|e| e.to_string())?,
            "--password" => password = value()?,
            "--anchor" => anchor = value()?,
            "--monster" => monster = u32::try_from(number(value()?)?).map_err(|e| e.to_string())?,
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
            "--sp-upgrade" => sp_upgrade = u32::try_from(number(value()?)?).map_err(|e| e.to_string())?,
            "--partner" => partner = Some(u32::try_from(number(value()?)?).map_err(|e| e.to_string())?),
            "--pet" => pet = Some(u32::try_from(number(value()?)?).map_err(|e| e.to_string())?),
            "--csv" => csv = Some(PathBuf::from(value()?)),
            "--ramp" => ramp = duration(&value()?)?,
            "--same-address" => own_address = false,
            "--keep-metrics" => reset_metrics = false,
            "--help" | "-h" => return Err(String::new()),
            other => return Err(format!("unknown argument `{other}`")),
        }
    }
    if buffs.is_empty() {
        buffs = vec![116, 72];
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
    })
}

/// The monster the bots fight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Target {
    id: u64,
    map: u16,
    x: u16,
    y: u16,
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
    /// The target's HP in percent at its last hit (101: none seen yet).
    target_hp: AtomicU64,
}

struct Shared {
    args: Args,
    mcp: McpClient,
    /// At most this many MCP calls at once (the server takes 8 connections by default).
    mcp_gate: Semaphore,
    target: Mutex<Option<Target>>,
    /// Monsters seen dying (their client IDs), for the target's keeper.
    deaths: mpsc::UnboundedSender<u64>,
    stop: watch::Receiver<bool>,
    counters: Counters,
    started: Instant,
}

impl Shared {
    fn target(&self) -> Option<Target> {
        *self.target.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn stopping(&self) -> bool {
        *self.stop.borrow()
    }

    /// Runs an MCP command; its JSON answer, or the error's text.
    async fn call(self: &Arc<Self>, command: &'static str, args: Value) -> Result<Value, String> {
        let _permit = self.mcp_gate.acquire().await.map_err(|e| e.to_string())?;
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

/// Creates the accounts that are missing; their names.
async fn accounts(args: &Args, from: usize, count: usize) -> Result<Vec<String>, String> {
    let names: Vec<String> = (from..from + count).map(|n| format!("bot{n:04}")).collect();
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
            role: Role::Player,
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
}

/// Logs a bot in and puts it in the world.
async fn enter(shared: &Shared, number: usize, account: &str) -> Result<Bot, String> {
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
        .find(|listed| listed.channel == args.channel)
        .ok_or_else(|| format!("no channel {} in the server list", args.channel))?;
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
        let mut name = String::from("Bot");
        name.push_str(account.trim_start_matches("bot"));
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
    })
}

/// Reads what the server sent until nothing comes for a moment (a bot between two MCP calls keeps reading).
async fn drain(shared: &Shared, bot: &mut Bot) -> Result<(), ClientError> {
    loop {
        match bot.client.recv_within(Duration::from_millis(2)).await {
            Ok(line) => observe(shared, bot, &line),
            Err(ClientError::TimedOut) => return Ok(()),
            Err(e) => return Err(e),
        }
    }
}

/// Sets a bot up over MCP: levels, skills, gear (worn with the real `wear`), buffs.
async fn setup(shared: &Arc<Shared>, bot: &mut Bot) -> Result<(), String> {
    let args = &shared.args;
    let name = bot.name.clone();
    let warn = |what: String| {
        shared.counters.setup_warnings.fetch_add(1, Ordering::Relaxed);
        eprintln!("# {name}: {what}");
    };
    if let Err(e) = shared
        .call(
            "player.level",
            json!({ "level": args.level, "job": args.job, "player": bot.name }),
        )
        .await
    {
        warn(e);
    }
    if let Err(e) = shared
        .call("skill.learn", json!({ "skill": "all", "player": bot.name }))
        .await
    {
        warn(e);
    }
    drain(shared, bot).await.map_err(|e| e.to_string())?;
    let worn = match shared.call("player.items", json!({ "player": bot.name })).await {
        Ok(items) => items["items"]
            .as_array()
            .map(|items| {
                items
                    .iter()
                    .filter(|item| item["pocket"] == "worn")
                    .filter_map(|item| {
                        Some((
                            item["vnum"].as_u64()?,
                            item["rarity"].as_i64()?,
                            item["upgrade"].as_u64()?,
                        ))
                    })
                    .collect()
            })
            .unwrap_or_default(),
        Err(e) => {
            warn(e);
            Vec::new()
        }
    };
    let gear = &args.gear;
    for (vnum, weapon) in [(gear.weapon, true), (gear.secondary, false), (gear.armor, false)] {
        // Worn already as asked (a bot of an earlier run): nothing to make. A starting item of the same vnum is not.
        if vnum == 0 || worn.contains(&(u64::from(vnum), i64::from(gear.rarity), u64::from(gear.upgrade))) {
            continue;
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
                warn(e);
                continue;
            }
        };
        let Some(slot) = slot else {
            warn(format!("item {vnum}: no pocket slot in the answer"));
            continue;
        };
        if weapon {
            for (command, extra) in [
                ("item.shell", ("action", "random")),
                ("item.runes", ("level", "random")),
            ] {
                let mut call = Map::new();
                call.insert("slot".into(), json!(slot.to_string()));
                call.insert(extra.0.into(), json!(extra.1));
                call.insert("player".into(), json!(bot.name));
                if let Err(e) = shared.call(command, Value::Object(call)).await {
                    warn(e);
                }
            }
        }
        bot.client
            .send(&format!("wear {slot} 0"))
            .await
            .map_err(|e| format!("wear: {e}"))?;
        drain(shared, bot).await.map_err(|e| e.to_string())?;
    }
    for card in &args.buffs {
        if let Err(e) = shared
            .call("buff.apply", json!({ "card": card.to_string(), "player": bot.name }))
            .await
        {
            warn(e);
        }
    }
    drain(shared, bot).await.map_err(|e| e.to_string())?;
    if let Some((vnum, upgrade)) = args.sp
        && let Err(e) = transform(shared, bot, vnum, upgrade).await
    {
        warn(e);
    }
    // A bot of an earlier run keeps its team: a kind already there is not asked again.
    let team: Vec<String> = match shared.call("mate.list", json!({ "player": bot.name })).await {
        Ok(list) => list
            .as_array()
            .into_iter()
            .flatten()
            .filter(|mate| mate["in_team"] == true)
            .filter_map(|mate| mate["kind"].as_str().map(str::to_owned))
            .collect(),
        Err(e) => {
            warn(e);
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
        let call = json!({ "vnum": vnum, "kind": kind, "where": "team", "player": bot.name });
        if let Err(e) = shared.call("mate.add", call).await {
            warn(e);
        }
    }
    drain(shared, bot).await.map_err(|e| e.to_string())
}

/// A bot wears a specialist card made at `upgrade` and transforms with it: `wear`, `sl 0`, the bar, `sl 1`.
async fn transform(shared: &Arc<Shared>, bot: &mut Bot, vnum: u32, upgrade: u32) -> Result<(), String> {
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
    drain(shared, bot).await.map_err(|e| e.to_string())?;
    bot.client.send("sl 0").await.map_err(|e| format!("sl 0: {e}"))?;
    // The bar (2 s by the reference's rule; `specialists.toml`), read meanwhile.
    let bar = Instant::now();
    while bar.elapsed() < Duration::from_millis(2_100) {
        drain(shared, bot).await.map_err(|e| e.to_string())?;
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    bot.client.send("sl 1").await.map_err(|e| format!("sl 1: {e}"))?;
    drain(shared, bot).await.map_err(|e| e.to_string())
}

/// Puts a bot next to the target; `false` when there is none yet or the teleport failed.
async fn approach(shared: &Arc<Shared>, bot: &mut Bot) -> bool {
    let Some(target) = shared.target() else {
        return false;
    };
    // The bot's own cell around the target, then others further out, then the target's own cell: the first walkable.
    let n = bot.number;
    let cells = [
        fight::around(target.x, target.y, n, 1),
        fight::around(target.x, target.y, n + 3, 1),
        fight::around(target.x, target.y, n + 5, 1),
        fight::around(target.x, target.y, n, 2),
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

/// What a bot learns from a line: its own and the target's places, deaths, hits.
fn observe(shared: &Shared, bot: &mut Bot, line: &str) {
    let counters = &shared.counters;
    counters.received.fetch_add(1, Ordering::Relaxed);
    if client::header_of(line) == "at" {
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
    // Its own mates: `in 2 <vnum> <id> … 3 <owner> …` (owner kind 3 in the 11th field); gone with `out 2 <id>`.
    let words: Vec<&str> = line.split(' ').collect();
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
    match fight::read_line(line) {
        Seen::At { entity, x, y } => {
            if entity == (1, bot.character) {
                bot.cell = (x, y);
            } else if entity.0 == 3 {
                let mut target = shared.target.lock().unwrap_or_else(PoisonError::into_inner);
                if let Some(target) = target.as_mut().filter(|t| t.id == entity.1 && t.map == bot.map) {
                    target.x = x;
                    target.y = y;
                }
            }
        }
        Seen::Died((3, id)) => {
            if shared.target().is_some_and(|t| t.id == id) {
                let _ = shared.deaths.send(id);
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
                if shared.target().is_some_and(|t| t.id == target.1) {
                    counters.target_hp.store(u64::from(hp_percent), Ordering::Relaxed);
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
async fn run_bot(shared: Arc<Shared>, number: usize, account: String) {
    let counters = &shared.counters;
    let mut bot = match enter(&shared, number, &account).await {
        Ok(bot) => bot,
        Err(e) => {
            counters.failed.fetch_add(1, Ordering::Relaxed);
            eprintln!("# {account}: {e}");
            return;
        }
    };
    counters.entered.fetch_add(1, Ordering::Relaxed);
    counters.online.fetch_add(1, Ordering::Relaxed);
    let ended = async {
        setup(&shared, &mut bot).await?;
        fight_loop(&shared, &mut bot).await
    }
    .await;
    counters.online.fetch_sub(1, Ordering::Relaxed);
    if let Err(e) = ended {
        counters.lost.fetch_add(1, Ordering::Relaxed);
        eprintln!("# {}: {e}", bot.name);
    }
    bot.client.close().await;
}

/// The fight: reads everything, attacks at the rotation's rhythm, walks or teleports back in reach, waits out its
/// deaths.
async fn fight_loop(shared: &Arc<Shared>, bot: &mut Bot) -> Result<(), String> {
    let counters = &shared.counters;
    let clock = Instant::now();
    let mut rotation = Rotation::new(shared.args.skills.clone(), Duration::ZERO);
    let mut dead = false;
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
                        dead = true;
                        counters.bot_deaths.fetch_add(1, Ordering::Relaxed);
                    }
                    Seen::Revived(entity) if entity == (1, bot.character) => {
                        dead = false;
                        placed_on = None;
                    }
                    Seen::Ready(cast) => rotation.reset(cast, clock.elapsed()),
                    _ => {}
                }
                observe(shared, bot, &line);
                continue;
            }
            Err(ClientError::TimedOut) => {}
            Err(e) => break Err(e.to_string()),
        }
        let Some(target) = shared.target().filter(|_| !dead) else {
            set_fighting(false, &mut fighting);
            continue;
        };
        // A new target, or too far from it: back next to it (a walk when close, else a teleport).
        let distance = fight::octile(bot.cell, (target.x, target.y));
        if placed_on != Some(target.id) || bot.map != target.map || distance > 6 {
            set_fighting(false, &mut fighting);
            if approach(shared, bot).await {
                placed_on = Some(target.id);
                mates_placed = false;
            } else {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            continue;
        }
        if distance > 2 {
            let (x, y) = fight::around(target.x, target.y, bot.number, 1);
            bot.client.walk(x, y, bot.speed).await.map_err(|e| e.to_string())?;
            bot.cell = (x, y);
        }
        set_fighting(true, &mut fighting);
        if !bot.mates.is_empty() && clock.elapsed() >= mates_next {
            if !mates_placed {
                let mut line = format!("ptctl {} {}", bot.map, bot.mates.len());
                for (n, mate) in bot.mates.iter().enumerate() {
                    let (x, y) = fight::around(target.x, target.y, bot.number + 11 * (n + 1), 1);
                    line.push_str(&format!(" {mate} {x} {y}"));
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
            bot.client
                .send(&format!("u_s {} 3 {}", skill.cast, target.id))
                .await
                .map_err(|e| e.to_string())?;
            counters.hits_sent.fetch_add(1, Ordering::Relaxed);
        }
    };
    set_fighting(false, &mut fighting);
    result
}

/// Keeps a target alive: spawns it at the anchor, and again after each death.
async fn keep_target(shared: Arc<Shared>, mut deaths: mpsc::UnboundedReceiver<u64>) {
    let args = &shared.args;
    let mut waited = false;
    loop {
        if shared.stopping() {
            return;
        }
        if shared.target().is_none() {
            match spawn_target(&shared).await {
                Ok(target) => {
                    println!(
                        "# target {} (vnum {}) at map {} ({}, {})",
                        target.id, args.monster, target.map, target.x, target.y
                    );
                    shared.counters.target_hp.store(100, Ordering::Relaxed);
                    *shared.target.lock().unwrap_or_else(PoisonError::into_inner) = Some(target);
                }
                Err(e) => {
                    if !waited {
                        eprintln!("# no target yet: {e} (retrying every 2 s)");
                        waited = true;
                    }
                    tokio::time::sleep(Duration::from_secs(2)).await;
                    continue;
                }
            }
        }
        // Wait for its death, looking at the stop now and then.
        match tokio::time::timeout(Duration::from_millis(500), deaths.recv()).await {
            Ok(Some(id)) => {
                let mut target = shared.target.lock().unwrap_or_else(PoisonError::into_inner);
                if target.is_some_and(|t| t.id == id) {
                    *target = None;
                    let kills = shared.counters.kills.fetch_add(1, Ordering::Relaxed) + 1;
                    println!(
                        "# kill {kills}: target {id} died after {:.1} s of the run",
                        shared.started.elapsed().as_secs_f64()
                    );
                }
            }
            Ok(None) => return,
            Err(_) => {}
        }
    }
}

async fn spawn_target(shared: &Arc<Shared>) -> Result<Target, String> {
    let args = &shared.args;
    let answer = shared
        .call(
            "monster.spawn",
            json!({ "vnum": args.monster, "amount": 1, "moves": "no", "player": args.anchor }),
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

/// One second's line of measurements.
const COLUMNS: &str = "t_s,bots_online,bots_fighting,bots_entered,bots_failed,bots_lost,hits_sent_ps,hits_landed_ps,\
damage_ps,refused_ps,packets_received_ps,server_packets_ps,bot_deaths,kills,target_hp_pct,server_rss_mb,server_cpu_pct,\
heap_live_mb,step_p50_us,step_p99_us,step_max_us,mcp_ms";

#[derive(Default)]
struct Totals {
    seconds: u64,
    cpu_sum: f64,
    cpu_max: f64,
    rss_max: f64,
    p99_max: f64,
    hits: u64,
    online_max: u64,
}

/// Every second: the counters' rates, the server process, `metrics` and `memory`.
async fn measure(shared: Arc<Shared>, pid: Option<u32>) -> Totals {
    let args = &shared.args;
    let mut csv = args.csv.as_ref().and_then(|path| match std::fs::File::create(path) {
        Ok(mut file) => {
            let _ = writeln!(file, "{COLUMNS}");
            Some(file)
        }
        Err(e) => {
            eprintln!("# --csv {}: {e}", path.display());
            None
        }
    });
    println!("{COLUMNS}");
    let counters = &shared.counters;
    let mut last = (0, 0, 0, 0, 0, 0u64);
    let mut last_proc = pid.and_then(fight::sample);
    let mut last_time = Instant::now();
    let mut last_packets: Option<u64> = None;
    let mut totals = Totals::default();
    let mut tick = tokio::time::interval(Duration::from_secs(1));
    tick.tick().await;
    if args.reset_metrics {
        let _ = shared.call("metrics.reset", json!({})).await;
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
            0u64,
        );
        let rate = |now: u64, before: u64| (now.saturating_sub(before)) as f64 / elapsed;
        let (hits, landed, damage, refused, received) = (
            rate(current.0, last.0),
            rate(current.1, last.1),
            rate(current.2, last.2),
            rate(current.3, last.3),
            rate(current.4, last.4),
        );
        last = current;
        let sample = pid.and_then(fight::sample);
        let (rss, cpu) = match (sample, last_proc) {
            (Some(now), Some(before)) => (
                now.resident as f64 / 1_048_576.0,
                (now.ticks.saturating_sub(before.ticks)) as f64 / fight::TICKS_PER_SECOND as f64 / elapsed * 100.0,
            ),
            (Some(now), None) => (now.resident as f64 / 1_048_576.0, f64::NAN),
            _ => (f64::NAN, f64::NAN),
        };
        last_proc = sample;
        let asked = Instant::now();
        let metrics = shared.call("metrics", json!({})).await.ok();
        if args.reset_metrics {
            let _ = shared.call("metrics.reset", json!({})).await;
        }
        let memory = shared.call("memory", json!({})).await.ok();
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
        let online = counters.online.load(Ordering::Relaxed);
        let mut line = String::new();
        let _ = write!(
            line,
            "{:.0},{online},{},{},{},{},{hits:.0},{landed:.0},{damage:.0},{refused:.0},{received:.0},{server_packets:.0},{},{},{},\
             {rss:.1},{cpu:.1},{heap:.1},{p50:.1},{p99:.1},{max:.1},{mcp_ms:.1}",
            shared.started.elapsed().as_secs_f64(),
            counters.fighting.load(Ordering::Relaxed),
            counters.entered.load(Ordering::Relaxed),
            counters.failed.load(Ordering::Relaxed),
            counters.lost.load(Ordering::Relaxed),
            counters.bot_deaths.load(Ordering::Relaxed),
            counters.kills.load(Ordering::Relaxed),
            counters.target_hp.load(Ordering::Relaxed),
        );
        println!("{line}");
        if let Some(file) = csv.as_mut() {
            let _ = writeln!(file, "{line}");
        }
        totals.seconds += 1;
        if !cpu.is_nan() {
            totals.cpu_sum += cpu;
            totals.cpu_max = totals.cpu_max.max(cpu);
        }
        if !rss.is_nan() {
            totals.rss_max = totals.rss_max.max(rss);
        }
        if !p99.is_nan() {
            totals.p99_max = totals.p99_max.max(p99);
        }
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
    let (stop_tx, stop) = watch::channel(false);
    let (deaths_tx, deaths) = mpsc::unbounded_channel();
    let shared = Arc::new(Shared {
        args: args.clone(),
        mcp,
        mcp_gate: Semaphore::new(4),
        target: Mutex::new(None),
        deaths: deaths_tx,
        stop,
        counters: Counters::default(),
        started: Instant::now(),
    });
    shared.counters.target_hp.store(101, Ordering::Relaxed);
    // The server must answer before anything starts.
    shared.call("metrics", json!({})).await?;

    let stopped = Arc::new(AtomicBool::new(false));
    {
        let stopped = Arc::clone(&stopped);
        tokio::spawn(async move {
            if tokio::signal::ctrl_c().await.is_ok() {
                stopped.store(true, Ordering::Relaxed);
            }
        });
    }
    let keeper = tokio::spawn(keep_target(Arc::clone(&shared), deaths));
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
                        bots.push(tokio::spawn(run_bot(Arc::clone(&shared), next + offset, account)));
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
    let _ = keeper.await;
    let totals = measurer.await.unwrap_or_default();
    let c = &shared.counters;
    println!(
        "# summary: {:.0} s, {} bot(s) entered ({} at most at once), {} failed to enter, {} lost; {} hits sent, {} \
         landed, {} refused, {} damage; {} mate orders; {} bot deaths; {} kill(s) of the target; server CPU mean {:.1} % (max {:.1} %), \
         resident at most {:.1} MB, step p99 at most {:.1} µs",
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
        c.bot_deaths.load(Ordering::Relaxed),
        c.kills.load(Ordering::Relaxed),
        totals.cpu_sum / totals.seconds.max(1) as f64,
        totals.cpu_max,
        totals.rss_max,
        totals.p99_max,
    );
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
        .worker_threads(2)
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
