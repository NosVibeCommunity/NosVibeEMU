//! The live budgets (`docs/spec/toolkit/budgets.md`): the `server` binary on a scratch PostgreSQL database, measured
//! from outside and through MCP (`memory`, `metrics`), with the swarm. Nightly, optimised, through `xtask mem` and
//! `xtask bench`; ignored otherwise (they start processes and take seconds).
//!
//! The content is the synthetic set, or the folder `NOSVIBE_FULL_CONTENT` names (the nightly runner's checkout of the
//! content repository).

use super::live::{Killed, SERVER, database_url, free_port, wait_for_port};
use control::client::McpClient;
use control::http::Token;
use persistence::scratch::ScratchDatabase;
use serde_json::{Map, Value, json};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use testkit::budgets::{check, report};
use testkit::swarm::{Swarm, SwarmConfig, Walker};

const TOKEN: &str = "budget-test-token-0123456789abcdef01234";

/// Bots of the measurements (plan §11: 100).
const BOTS: usize = 100;

fn content_dir() -> PathBuf {
    std::env::var_os("NOSVIBE_FULL_CONTENT").map_or_else(
        || PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content"),
        PathBuf::from,
    )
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
    /// Starts `server run` with `channels` channels on `url`, in development mode (fixtures), logging warnings only.
    fn start(runtime: &tokio::runtime::Runtime, url: &str, channels: u8, name: &str) -> Self {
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
            content = content_dir().display(),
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
        let child = Command::new(SERVER)
            .args(["run", "--config"])
            .arg(&config)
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
    let url = database_url(scratch.name());
    let mut failures = Vec::new();

    let one = Live::start(&runtime, &url, 1, "one");
    failures.extend(check("start_ms", one.started_in.as_millis() as f64).err());
    std::thread::sleep(Duration::from_secs(1));
    let idle = number(&one.memory()["resident_bytes"]);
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

    let three = Live::start(&runtime, &url, 3, "three");
    std::thread::sleep(Duration::from_secs(1));
    let three_rss = number(&three.memory()["resident_bytes"]);
    let extra = ((three_rss - idle) / 2.0).max(0.0).round();
    failures.extend(check("extra_channel_rss_bytes", extra).err());
    drop(three);
    runtime.block_on(scratch.drop_database()).unwrap();
    assert!(failures.is_empty(), "{failures:#?}");
}

/// Shard step p99 with 100 bots on one map, each acting twice a second (plan §11). Without the movement system the
/// walks are inbound packets no system handles; with batch B they are checked walks broadcast as `mv`.
#[test]
#[ignore = "starts the server binary; run optimised with `xtask bench`"]
fn step() {
    let runtime = tokio();
    let scratch = runtime.block_on(ScratchDatabase::create()).unwrap();
    let url = database_url(scratch.name());
    let live = Live::start(&runtime, &url, 1, "step");
    let accounts = live.bots(BOTS);
    let (swarm, failed) = runtime.block_on(Swarm::enter(&live.swarm(accounts)));
    assert!(failed.is_empty(), "{failed:?}");
    std::thread::sleep(Duration::from_secs(1));
    live.call("metrics.reset", Value::Object(Map::new()));
    let speed = content::load(&content_dir())
        .unwrap()
        .world()
        .base_speed(ids::Class::Adventurer);
    let walker = Walker {
        a: (12, 6),
        b: (13, 6),
        speed,
    };
    runtime.block_on(swarm.act(Arc::new(walker), Duration::from_millis(500), Duration::from_secs(10)));
    let metrics = live.call("metrics", Value::Object(Map::new()));
    let report_ = runtime.block_on(swarm.leave());
    assert_eq!(report_.lost, 0, "{report_:?}");
    let shard = &metrics["shards"][0];
    let steps = &shard["steps"];
    report("step_count", number(&steps["count"]));
    report("step_p50_ns", number(&steps["p50_ns"]));
    report("swarm_actions", report_.actions as f64);
    let handled = number(&shard["packets"]) + number(&shard["unknown_packets"]);
    assert!(handled >= report_.actions as f64 * 0.9, "{metrics} {report_:?}");
    drop(live);
    runtime.block_on(scratch.drop_database()).unwrap();
    check("step_p99_ns", number(&steps["p99_ns"])).unwrap();
}
