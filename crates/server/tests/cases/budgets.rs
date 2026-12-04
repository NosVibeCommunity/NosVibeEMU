//! The live budgets (`docs/spec/toolkit/budgets.md`): the `server` binary on a scratch PostgreSQL database, measured
//! from outside and through MCP (`memory`, `metrics`), with the swarm. Nightly, optimised, through `xtask mem` and
//! `xtask bench`; ignored otherwise (they start processes and take seconds).
//!
//! Every measurement runs on the synthetic content, so its numbers compare across machines and nights. When
//! `NOSVIBE_FULL_CONTENT` names a checkout of the content repository (the nightly runner's), `memory` also starts the
//! server on it and gates its start time and idle resident size under keys of their own (`full_content_*`; D26).
//! Decision D33: these are regression alarms, not targets.

use super::live::{Killed, free_port, isolated, wait_for_port};
use control::client::McpClient;
use control::http::Token;
use persistence::scratch::ScratchDatabase;
use serde_json::{Map, Value, json};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::Stdio;
use std::sync::Arc;
use std::time::{Duration, Instant};
use testkit::budgets::{check, report};
use testkit::swarm::{Patrol, Swarm, SwarmConfig};

const TOKEN: &str = "budget-test-token-0123456789abcdef01234";

/// Bots of the measurements (plan §11: 100).
const BOTS: usize = 100;

/// The variable that names a checkout of the full content (`xtask::measure::FULL_CONTENT_ENV`).
const FULL_CONTENT_ENV: &str = "NOSVIBE_FULL_CONTENT";

fn synthetic_content() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content")
}

/// The full content's checkout, when the machine has one.
fn full_content() -> Option<PathBuf> {
    std::env::var_os(FULL_CONTENT_ENV)
        .filter(|dir| !dir.is_empty())
        .map(PathBuf::from)
}

/// A running server binary with MCP.
struct Live {
    _process: Killed,
    login: SocketAddr,
    mcp: McpClient,
    /// From the spawn to the login port accepting.
    started_in: Duration,
}

impl Live {
    /// Starts `server run` with `channels` channels on `url` and `content`, in development mode (fixtures), logging
    /// warnings only.
    fn start(
        runtime: &tokio::runtime::Runtime,
        url: &str,
        content: &std::path::Path,
        channels: u8,
        name: &str,
    ) -> Self {
        let (login, mcp) = (free_port(), free_port());
        let dir = std::env::temp_dir().join(format!("nosvibe-budgets-{name}-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let mut text = format!(
            "[server]\nname = \"Budgets\"\nlog = \"warn\"\nmode = \"development\"\n\
             [login]\nbind = \"127.0.0.1:{login}\"\n\
             [database]\nurl = \"{url}\"\n\
             [world]\ncontent = \"{content}\"\nseed = 1\nrecordings = \"{recordings}\"\n\
             [limits]\nconnections_per_address = 1000\nconnection_burst = 1000\nconnection_refill_ms = 1\n\
             login_attempt_burst = 1000\nlogin_attempt_refill_ms = 1\n\
             [control]\nmcp_bind = \"127.0.0.1:{mcp}\"\n",
            content = content.display(),
            recordings = dir.join("recordings").display(),
        );
        for id in 1..=channels {
            text.push_str(&format!(
                "[[channels]]\nid = {id}\nbind = \"127.0.0.1:{}\"\npublic_address = \"127.0.0.1\"\ncapacity = 500\n",
                free_port()
            ));
        }
        let config = dir.join("server.toml");
        std::fs::write(&config, text).unwrap();
        let started = Instant::now();
        // Isolated: an inherited `NOSVIBE_DATABASE_URL` would put the 101 bots' fixtures in that database.
        let child = isolated(url, &["run"], &config)
            .env(server::config::CONTROL_TOKEN_VAR, TOKEN)
            .stderr(Stdio::inherit())
            .spawn()
            .unwrap();
        let login = SocketAddr::from(([127, 0, 0, 1], login));
        runtime.block_on(wait_for_port(login));
        let started_in = started.elapsed();
        let mcp_addr = SocketAddr::from(([127, 0, 0, 1], mcp));
        runtime.block_on(wait_for_port(mcp_addr));
        Self {
            _process: Killed(child),
            login,
            mcp: McpClient::new(mcp_addr, Token::new(TOKEN).unwrap(), Duration::from_secs(60)),
            started_in,
        }
    }

    fn call(&self, command: &str, args: Value) -> Value {
        let Value::Object(args) = args else { panic!() };
        let answer = self.mcp.call(command, args).unwrap();
        assert!(!answer.is_error, "{command}: {}", answer.text);
        serde_json::from_str(&answer.text).unwrap()
    }

    /// Accounts `bot000`... with a character in slot 0 on the start of the synthetic town.
    fn bots(&self, count: usize) -> Vec<String> {
        (0..count)
            .map(|n| {
                let account = format!("bot{n:03}");
                self.call(
                    "fixture.apply",
                    json!({ "fixture": {
                        "account": account, "password": "secret",
                        "characters": [{ "slot": 0, "name": format!("Bot{n:03}"), "map": 1, "x": 12, "y": 6 }],
                    }}),
                );
                account
            })
            .collect()
    }

    fn swarm(&self, accounts: Vec<String>) -> SwarmConfig {
        SwarmConfig {
            login: self.login,
            accounts,
            password: "secret".into(),
            channel: 1,
            ramp: Duration::from_millis(5),
            enter_timeout: Duration::from_secs(30),
        }
    }

    fn memory(&self) -> Value {
        self.call("memory", Value::Object(Map::new()))
    }

    /// The idle server's resident size and the allocator's live bytes, each the median of five readings 200 ms apart
    /// from one second after the start: one reading moves by pages from one moment to the next.
    fn settled(&self) -> (f64, f64) {
        std::thread::sleep(Duration::from_secs(1));
        let mut rss = Vec::with_capacity(READINGS);
        let mut heap = Vec::with_capacity(READINGS);
        for n in 0..READINGS {
            if n > 0 {
                std::thread::sleep(Duration::from_millis(200));
            }
            let memory = self.memory();
            rss.push(number(&memory["resident_bytes"]));
            heap.push(number(&memory["allocator"]["live_bytes"]));
        }
        (median(rss), median(heap))
    }
}

/// Readings of an idle server's memory.
const READINGS: usize = 5;

fn median(mut values: Vec<f64>) -> f64 {
    values.sort_by(f64::total_cmp);
    values.get(values.len() / 2).copied().unwrap_or(0.0)
}

fn number(value: &Value) -> f64 {
    value.as_f64().unwrap_or_else(|| panic!("not a number: {value}"))
}

fn tokio() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(4)
        .enable_all()
        .build()
        .unwrap()
}

/// Start time, idle server, each extra idle channel, idle in-world session.
#[test]
#[ignore = "starts the server binary; run optimised with `xtask mem`"]
fn memory() {
    let runtime = tokio();
    let scratch = runtime.block_on(ScratchDatabase::create()).unwrap();
    let url = scratch.url().to_owned();
    let mut failures = Vec::new();

    let synthetic = synthetic_content();
    let one = Live::start(&runtime, &url, &synthetic, 1, "one");
    failures.extend(check("start_ms", one.started_in.as_millis() as f64).err());
    let (idle, idle_heap) = one.settled();
    failures.extend(check("idle_server_rss_bytes", idle).err());

    // One bot first: what the first session warms once (tables, the map instance) is not a session's cost.
    let accounts = one.bots(BOTS + 1);
    let (warm, failed) = runtime.block_on(Swarm::enter(&one.swarm(accounts[..1].to_vec())));
    assert!(failed.is_empty(), "{failed:?}");
    std::thread::sleep(Duration::from_secs(1));
    let before = number(&one.memory()["allocator"]["live_bytes"]);
    let (swarm, failed) = runtime.block_on(Swarm::enter(&one.swarm(accounts[1..].to_vec())));
    assert!(failed.is_empty(), "{failed:?}");
    std::thread::sleep(Duration::from_secs(2));
    let memory = one.memory();
    assert_eq!(memory["allocator"]["installed"], json!(true));
    let after = number(&memory["allocator"]["live_bytes"]);
    let per_session = ((after - before) / BOTS as f64).round();
    failures.extend(check("idle_session_bytes", per_session).err());
    report(
        "swarm_enter_p99_ms",
        (swarm.report().enter.quantile(0.99) / 1_000_000) as f64,
    );
    runtime.block_on(async {
        swarm.leave().await;
        warm.leave().await;
    });
    drop(one);

    // Two channels more (and a second shard thread): what each costs, against the plan's ceiling. A channel costs a
    // few pages, below what one reading resolves: the allocator's bytes are reported beside it.
    let three = Live::start(&runtime, &url, &synthetic, 3, "three");
    let (three_rss, three_heap) = three.settled();
    let extra = ((three_rss - idle) / 2.0).max(0.0).round();
    failures.extend(check("extra_channel_rss_bytes", extra).err());
    report("extra_channel_heap_bytes", ((three_heap - idle_heap) / 2.0).round());
    drop(three);

    // The full content (every map and grid), when the machine has a checkout: its start (content loaded and checked,
    // its digest computed) and its idle resident size, against budgets of their own.
    if let Some(full) = full_content() {
        let server = Live::start(&runtime, &url, &full, 1, "full");
        failures.extend(check("full_content_start_ms", server.started_in.as_millis() as f64).err());
        let (rss, heap) = server.settled();
        failures.extend(check("full_content_idle_server_rss_bytes", rss).err());
        report("full_content_idle_heap_bytes", heap);
        report(
            "full_content_grid_bytes",
            number(&server.memory()["content"]["grid_bytes"]),
        );
        drop(server);
    }
    runtime.block_on(scratch.drop_database()).unwrap();
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Shard step p99 with 100 bots on one map, each walking twice a second (plan §11): every walk checked by the movement
/// system, answered with `cond` and shown to the 99 others as `mv` (`Patrol`: a ring of cells, each bot from its own
/// place on it).
///
/// The number counts only under the planned load: every bot is in the world when it is sampled, the swarm sent at
/// least 90 % of the planned actions, the shard handled all of them before the sample (a swarm that fell behind
/// would measure p99 under a lighter load), and the walks were accepted: every bot stands on the ring, and the bots
/// read at least 90 % of the `mv`s the walks make, counted as `mv`s (refused walks would be a `cond` and a `tp` each,
/// a lighter load: none may come).
#[test]
#[ignore = "starts the server binary; run optimised with `xtask bench`"]
fn step() {
    const PERIOD: Duration = Duration::from_millis(500);
    const ACTING: Duration = Duration::from_secs(10);
    let runtime = tokio();
    let scratch = runtime.block_on(ScratchDatabase::create()).unwrap();
    let url = scratch.url().to_owned();
    let synthetic = synthetic_content();
    let live = Live::start(&runtime, &url, &synthetic, 1, "step");
    let accounts = live.bots(BOTS);
    let (swarm, failed) = runtime.block_on(Swarm::enter(&live.swarm(accounts)));
    assert!(failed.is_empty(), "{failed:?}");
    std::thread::sleep(Duration::from_secs(1));
    live.call("metrics.reset", Value::Object(Map::new()));
    let speed = content::load(&synthetic)
        .unwrap()
        .view::<runtime::HostReads>()
        .base_speed(ids::Class::Adventurer);
    let patrol = Patrol::town(speed);
    let handled = |metrics: &Value| {
        let shard = &metrics["shards"][0];
        number(&shard["packets"]) + number(&shard["unknown_packets"])
    };
    // The shard's packet counters run since its start: what the bots' entries sent is the baseline.
    let baseline = handled(&live.call("metrics", Value::Object(Map::new())));
    let before = swarm.report();
    runtime.block_on(swarm.act(Arc::new(patrol.clone()), PERIOD, ACTING));
    let sent = swarm.report();
    let planned = BOTS as f64 * ACTING.as_secs_f64() / PERIOD.as_secs_f64();
    report("swarm_actions", sent.actions as f64);
    report("swarm_actions_planned", planned);
    assert!(
        sent.actions as f64 >= planned * 0.9,
        "the swarm fell behind: {} actions of {planned} planned",
        sent.actions
    );
    assert_eq!(sent.lost, 0, "{sent:?}");

    // Sampled once the shard handled every action the swarm sent (it may still be working through the last ones).
    let handled = |metrics: &Value| handled(metrics) - baseline;
    let deadline = Instant::now() + Duration::from_secs(5);
    let metrics = loop {
        let metrics = live.call("metrics", Value::Object(Map::new()));
        if handled(&metrics) >= sent.actions as f64 || Instant::now() > deadline {
            break metrics;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let shard = &metrics["shards"][0];
    assert!(
        handled(&metrics) >= sent.actions as f64,
        "the shard handled {} of {} actions: {metrics}",
        handled(&metrics),
        sent.actions
    );
    assert_eq!(
        number(&shard["players"]),
        BOTS as f64,
        "every bot in the world: {metrics}"
    );
    let players = live.call("players.list", Value::Object(Map::new()));
    for player in players.as_array().unwrap() {
        let cell = (number(&player["x"]) as u16, number(&player["y"]) as u16);
        assert!(patrol.ring.contains(&cell), "a walk was refused: {player}");
    }
    // Each accepted walk is an `mv` to the 99 others (and a `cond` to the walker): the bots read them, the last ones
    // within a few seconds.
    let shown = (sent.actions * (BOTS as u64 - 1)) as f64 * 0.9;
    let deadline = Instant::now() + Duration::from_secs(5);
    while ((swarm.report().moves - before.moves) as f64) < shown && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(20));
    }
    let left = runtime.block_on(swarm.leave());
    assert_eq!(left.lost, 0, "{left:?}");
    report("swarm_received", (left.received - before.received) as f64);
    let moves = (left.moves - before.moves) as f64;
    report("swarm_moves", moves);
    assert!(
        moves >= shown,
        "the bots read {moves} `mv`s of the walks, below {shown}"
    );
    assert_eq!(
        left.teleports - before.teleports,
        0,
        "walks were refused (each a `tp`): {left:?}"
    );
    let steps = &shard["steps"];
    report("step_count", number(&steps["count"]));
    report("step_p50_ns", number(&steps["p50_ns"]));
    drop(live);
    runtime.block_on(scratch.drop_database()).unwrap();
    // The budget is an optimised build's (`xtask bench`); a debug build's step is several times slower, so there the
    // number is reported, not gated, and the load conditions above still are.
    if cfg!(debug_assertions) {
        report("step_p99_ns", number(&steps["p99_ns"]));
    } else {
        check("step_p99_ns", number(&steps["p99_ns"])).unwrap();
    }
}
