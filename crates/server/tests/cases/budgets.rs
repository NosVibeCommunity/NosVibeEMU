//! The live budgets (`docs/spec/toolkit/budgets.md`): the `server` binary on a scratch PostgreSQL database, measured
//! from outside and through MCP (`memory`, `metrics`), with the swarm. Nightly, optimised, through `xtask mem` and
//! `xtask bench`; ignored otherwise (they start processes and take seconds).
//!
//! Every measurement runs on the synthetic content, so its numbers compare across machines and nights. `memory` also
//! starts the server on the full game data (the repository's `data/`, or the folder `NOSVIBE_FULL_CONTENT` names) and
//! gates its start time and idle resident size under keys of their own (`full_content_*`; D26), the
//! full content's load from files, its texts' heap bytes, a one-portal and a one-item reload of it (`content_*`, D53;
//! `item_reload_one_ms` with 100 bots wearing the item, D71). `step` then measures the step
//! under repeated reloads with the same swarm. Decision D33: these are regression alarms, not targets.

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

fn synthetic_content() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content")
}

/// The full game data (`data/`, or the folder `NOSVIBE_FULL_CONTENT` names).
fn full_content() -> PathBuf {
    testkit::harness::full_content_dir()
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

    /// Runs a command; its answer, and how long the call took (the request, the work, the answer).
    fn timed(&self, command: &str, args: Value) -> (Value, Duration) {
        let started = Instant::now();
        let answer = self.call(command, args);
        (answer, started.elapsed())
    }

    fn call(&self, command: &str, args: Value) -> Value {
        let Value::Object(args) = args else { panic!() };
        let answer = self.mcp.call(command, args).unwrap();
        assert!(!answer.is_error, "{command}: {}", answer.text);
        serde_json::from_str(&answer.text).unwrap()
    }

    /// Accounts `bot000`... with a character in slot 0 at the content's start, each wearing item `vnum` in `slot`
    /// (`item_reload_one_ms`: 100 wearers of the item a reload changes, D71).
    fn wearers(&self, count: usize, vnum: i64, slot: &str) -> Vec<String> {
        (0..count)
            .map(|n| {
                let account = format!("bot{n:03}");
                self.call(
                    "fixture.apply",
                    json!({ "fixture": {
                        "account": account, "password": "secret",
                        "characters": [{ "slot": 0, "name": format!("Bot{n:03}"),
                                         "items": [{ "vnum": vnum, "worn": slot }] }],
                    }}),
                );
                account
            })
            .collect()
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

/// A budget of the optimised binary: a time or a resident size, gated in an optimised build (`xtask mem`, `xtask
/// bench`), reported only in a debug one (several times slower, and its code alone adds megabytes of resident pages:
/// the synthetic idle server reads about 17.6 MB in debug against 12.7 MB optimised).
fn check_optimised(name: &str, value: f64) -> Result<(), String> {
    if cfg!(debug_assertions) {
        report(name, value);
        Ok(())
    } else {
        check(name, value)
    }
}

/// `text` with its first portal's `disabled` toggled: one portal changed, whether the content spells the field or
/// not (`disabled = false` included).
fn first_portal_disabled(text: &str) -> String {
    let disabled = first_entry(text, "portal")
        .get("disabled")
        .and_then(toml::Value::as_bool)
        .unwrap_or(false);
    first_entry_set(text, "portal", "disabled", toml::Value::Boolean(!disabled))
}

/// `text` with its first item's `job_level` changed (0 becomes 1, any other 0): one item's stats changed.
fn first_item_job_level(text: &str) -> String {
    let level = first_entry(text, "item")
        .get("job_level")
        .and_then(toml::Value::as_integer)
        .unwrap_or(0);
    first_entry_set(text, "item", "job_level", toml::Value::Integer(i64::from(level == 0)))
}

/// The first entry of a document's `[[array]]`.
fn first_entry(text: &str, array: &str) -> toml::Table {
    let document: toml::Table = toml::from_str(text).expect("a content file");
    document[array]
        .as_array()
        .and_then(|entries| entries.first())
        .and_then(toml::Value::as_table)
        .cloned()
        .unwrap_or_else(|| panic!("an entry of {array}"))
}

/// `text` with `key = value` in its first `[[array]]` entry, whether the entry spells the key or not. Read in the
/// parsed document; the line is written in the entry's block (no TOML writer here), and the result is parsed again to
/// check that it changed that field alone.
fn first_entry_set(text: &str, array: &str, key: &str, value: toml::Value) -> String {
    let mut entry = first_entry(text, array);
    let header = format!("[[{array}]]");
    // The first entry's block: from its header to the next table header.
    let start = text.find(&header).expect("an entry header");
    let body = start + header.len();
    let end = text[body..].find("\n[").map_or(text.len(), |next| body + next + 1);
    let line = format!("{key} = {value}");
    let block = &text[start..end];
    let spelled = block.match_indices('\n').map(|(at, _)| at + 1).find(|&at| {
        block[at..]
            .trim_start()
            .strip_prefix(key)
            .is_some_and(|rest| rest.trim_start().starts_with('='))
    });
    let edited = match spelled {
        Some(at) => {
            let to = block[at..].find('\n').map_or(block.len(), |end| at + end);
            format!("{}{}{}{}", &text[..start], &block[..at], line, &text[start + to..])
        }
        None => format!("{}\n{line}{}", &text[..body], &text[body..]),
    };
    entry.insert(key.into(), value);
    assert_eq!(
        first_entry(&edited, array),
        entry,
        "the first entry's {key} alone changed"
    );
    edited
}

/// Council P3B r2 (W9): the benchmark's one-portal change toggles `disabled` however the content spells it.
#[test]
fn the_first_portal_is_toggled_whether_or_not_it_spells_disabled() {
    let unspelled = "[[portal]]\nid = 1\nmap = 1\ntype = -1\n\n[[portal]]\nid = 2\nmap = 1\ntype = -1\n";
    let disabled = |text: &str| -> Vec<bool> {
        let document: toml::Table = toml::from_str(text).unwrap();
        document["portal"]
            .as_array()
            .unwrap()
            .iter()
            .map(|portal| portal.get("disabled").and_then(toml::Value::as_bool).unwrap_or(false))
            .collect()
    };
    let toggled = first_portal_disabled(unspelled);
    assert_eq!(disabled(&toggled), [true, false]);
    assert_eq!(disabled(&first_portal_disabled(&toggled)), [false, false]);
    let spelled = "[[portal]]\nid = 1\ndisabled = false\ntype = -1\n[[portal]]\nid = 2\ndisabled = false\n";
    assert_eq!(disabled(&first_portal_disabled(spelled)), [true, false]);
    let items = "[[item]]\nid = 1\nname = 1\n\n[[item]]\nid = 2\njob_level = 3\n";
    let once = first_item_job_level(items);
    assert_eq!(first_entry(&once, "item")["job_level"].as_integer(), Some(1));
    assert_eq!(
        first_entry(&first_item_job_level(&once), "item")["job_level"].as_integer(),
        Some(0)
    );
}

/// The first file of a content folder's `folder/` in name order: its path in the content and its text.
fn first_file(content: &std::path::Path, folder: &str) -> (String, String) {
    let mut names: Vec<String> = std::fs::read_dir(content.join(folder))
        .unwrap()
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.ends_with(".toml"))
        .collect();
    names.sort();
    let name = names.first().unwrap_or_else(|| panic!("a file in {folder}/")).clone();
    let text = std::fs::read_to_string(content.join(folder).join(&name)).unwrap();
    (format!("{folder}/{name}"), text)
}

/// Whether every shard of an applied report settled: a sample whose commit a shard did not settle (or ignored, gone or
/// stopped) does not time a reload (council P3B, U18).
fn assert_settled(report: &Value) {
    let shards = report["shards"]
        .as_array()
        .unwrap_or_else(|| panic!("no shards: {report}"));
    assert!(!shards.is_empty(), "{report}");
    for shard in shards {
        assert_eq!(shard["state"], "settled", "every shard settles: {report}");
    }
}

/// A one-portal reload of the server's content, end to end (`content_reload_one_ms`, D53): the overlay disables the
/// first portal and `content.apply` commits it to every shard until each settled, then the overlay is cleared and
/// applied again; each apply timed over MCP. The median of `rounds` pairs.
fn reload_one_ms(server: &Live, folder: &std::path::Path, rounds: usize) -> f64 {
    let (path, text) = first_file(folder, "portals");
    let edited = first_portal_disabled(&text);
    reload_ms(server, &path, &edited, "portals", rounds)
}

/// The first item of the first items file of a content folder: its number and the slot it is worn in.
fn first_item_worn(content: &std::path::Path) -> (i64, String) {
    let (_, text) = first_file(content, "items");
    let item = first_entry(&text, "item");
    let vnum = item["id"].as_integer().expect("an item number");
    let slot = item
        .get("slot")
        .and_then(toml::Value::as_str)
        .expect("the first item is worn (the full content's is a main weapon)");
    (vnum, slot.to_owned())
}

/// A one-item reload of the full content, end to end (`item_reload_one_ms`, D71): the first item of the first items
/// file gets another job level (a stats change, which worn items are reconciled for), written into the server's
/// content folder (the full content's items files pass the control endpoint's body limit, so not as an overlay), then
/// `content.apply` until every shard settled; then the file is written back and applied again. Timed over MCP, the
/// median of `rounds` pairs. The caller has 100 bots wearing the item in the world: the stats system rebuilds each
/// one's sheet and sends its window (`docs/spec/stats/api.md` §7) before the shard settles.
fn item_reload_one_ms(server: &Live, folder: &std::path::Path, rounds: usize) -> f64 {
    let (path, text) = first_file(folder, "items");
    let edited = first_item_job_level(&text);
    // The first rescan reads every file: not a reload's cost.
    server.call("content.apply", json!({}));
    let mut times = Vec::with_capacity(rounds * 2);
    for _ in 0..rounds {
        for written in [&edited, &text] {
            std::fs::write(folder.join(&path), written).unwrap();
            let (report, took) = server.timed("content.apply", json!({}));
            assert_eq!(report["result"], "applied", "{report}");
            assert_settled(&report);
            assert_eq!(
                report["diff"]["parts"]["item_stats"]["changed"]
                    .as_array()
                    .map(Vec::len),
                Some(1),
                "{report}"
            );
            times.push(took.as_secs_f64() * 1000.0);
        }
    }
    median(times)
}

/// A copy of a content folder under the system's temporary folder (its hidden entries, `.git`, left out), removed
/// when dropped: the one-item reload writes into it.
struct ContentCopy(PathBuf);

impl ContentCopy {
    fn new(from: &std::path::Path) -> Self {
        let to = std::env::temp_dir().join(format!("nosvibe-budgets-content-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&to);
        // The client's files and the importer's inputs (data/client/, data/importer/) are no content: not copied.
        copy_tree(from, &to, &["client", "importer"]);
        Self(to)
    }
}

impl Drop for ContentCopy {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Copies the folder `from` to `to`, but its hidden entries and the folders of `skip` at its top.
fn copy_tree(from: &std::path::Path, to: &std::path::Path, skip: &[&str]) {
    std::fs::create_dir_all(to).unwrap();
    for entry in std::fs::read_dir(from).unwrap() {
        let entry = entry.unwrap();
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') || skip.contains(&name.as_str()) {
            continue;
        }
        if entry.file_type().unwrap().is_dir() {
            copy_tree(&entry.path(), &to.join(entry.file_name()), &[]);
        } else {
            std::fs::copy(entry.path(), to.join(entry.file_name())).unwrap();
        }
    }
}

/// `rounds` pairs of applies: the overlay with `edited` at `path` (one definition of `part` changed), then the overlay
/// cleared; each apply timed until every shard settled. The median of the times.
fn reload_ms(server: &Live, path: &str, edited: &str, part: &str, rounds: usize) -> f64 {
    // The first rescan reads every file: not a reload's cost.
    server.call("content.apply", json!({}));
    let mut times = Vec::with_capacity(rounds * 2);
    for _ in 0..rounds {
        server.call("content.overlay", json!({ "files": { path: edited } }));
        let (changed, took) = server.timed("content.apply", json!({}));
        assert_eq!(changed["result"], "applied", "{changed}");
        assert_settled(&changed);
        assert_eq!(
            changed["diff"]["parts"][part]["changed"].as_array().map(Vec::len),
            Some(1),
            "{changed}"
        );
        times.push(took.as_secs_f64() * 1000.0);
        server.call("content.overlay", json!({ "clear": "yes" }));
        let (back, took) = server.timed("content.apply", json!({}));
        assert_eq!(back["result"], "applied", "{back}");
        assert_settled(&back);
        times.push(took.as_secs_f64() * 1000.0);
    }
    median(times)
}

/// The full content read, parsed, validated and digested from its files in this process (`content_load_full_ms`:
/// `content::prepare` from the empty version, as a start does), the median of three; and the heap bytes of its texts
/// (`content_text_bytes`: `Texts::heap_bytes`, every language).
fn load_full(folder: &std::path::Path) -> (f64, f64) {
    let mut text_bytes = 0;
    let times = (0..3)
        .map(|_| {
            let started = Instant::now();
            let content = content::load(folder).unwrap_or_else(|e| panic!("the full content: {e}"));
            let took = started.elapsed().as_secs_f64() * 1000.0;
            text_bytes = content.texts().heap_bytes();
            drop(content);
            took
        })
        .collect();
    (median(times), text_bytes as f64)
}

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
    failures.extend(check_optimised("start_ms", one.started_in.as_millis() as f64).err());
    let (idle, idle_heap) = one.settled();
    failures.extend(check_optimised("idle_server_rss_bytes", idle).err());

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
    failures.extend(check_optimised("extra_channel_rss_bytes", extra).err());
    report("extra_channel_heap_bytes", ((three_heap - idle_heap) / 2.0).round());
    drop(three);

    // The full content (every map and grid): its start (content loaded and checked, its digest computed) and its idle
    // resident size, against budgets of their own.
    {
        let full = full_content();
        let copy = ContentCopy::new(&full);
        let full = copy.0.clone();
        let server = Live::start(&runtime, &url, &full, 1, "full");
        failures.extend(check_optimised("full_content_start_ms", server.started_in.as_millis() as f64).err());
        let (rss, heap) = server.settled();
        failures.extend(check_optimised("full_content_idle_server_rss_bytes", rss).err());
        report("full_content_idle_heap_bytes", heap);
        report(
            "full_content_grid_bytes",
            number(&server.memory()["content"]["grid_bytes"]),
        );
        failures.extend(check_optimised("content_reload_one_ms", reload_one_ms(&server, &full, 5)).err());
        // 100 bots wearing the item the reload changes, in the world (D71).
        let (vnum, slot) = first_item_worn(&full);
        let wearers = server.wearers(BOTS, vnum, &slot);
        let (swarm, failed) = runtime.block_on(Swarm::enter(&server.swarm(wearers)));
        assert!(failed.is_empty(), "{failed:?}");
        let players = server.call("players.list", json!({}));
        assert_eq!(players.as_array().map(Vec::len), Some(BOTS), "{players}");
        let items = server.call("player.items", json!({ "player": "Bot000" }));
        assert_eq!(
            items["items"][0]["vnum"].as_i64(),
            Some(vnum),
            "the bots wear the item: {items}"
        );
        failures.extend(check_optimised("item_reload_one_ms", item_reload_one_ms(&server, &full, 5)).err());
        runtime.block_on(swarm.leave());
        drop(server);
        let (load_ms, text_bytes) = load_full(&full);
        failures.extend(check_optimised("content_load_full_ms", load_ms).err());
        failures.extend(check("content_text_bytes", text_bytes).err());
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
    let walked = swarm.report();
    let reloading = under_reloads(&runtime, &live, &swarm, &patrol, &synthetic);
    let busy = among_monsters(&runtime, &live, &swarm, &patrol);
    let left = runtime.block_on(swarm.leave());
    assert_eq!(left.lost, 0, "{left:?}");
    report("swarm_received", (walked.received - before.received) as f64);
    let moves = (walked.moves - before.moves) as f64;
    report("swarm_moves", moves);
    assert!(
        moves >= shown,
        "the bots read {moves} `mv`s of the walks, below {shown}"
    );
    assert_eq!(
        walked.teleports - before.teleports,
        0,
        "walks were refused (each a `tp`): {walked:?}"
    );
    let steps = &shard["steps"];
    report("step_count", number(&steps["count"]));
    report("step_p50_ns", number(&steps["p50_ns"]));
    drop(live);
    runtime.block_on(scratch.drop_database()).unwrap();
    // The budget is an optimised build's (`xtask bench`); a debug build's step is several times slower, so there the
    // number is reported, not gated, and the load conditions above still are.
    let mut failures: Vec<String> = check_optimised("step_p99_ns", number(&steps["p99_ns"]))
        .err()
        .into_iter()
        .collect();
    failures.extend(check_optimised("reload_step_p99_ns", reloading.step_p99_ns).err());
    failures.extend(check_optimised("content_commit_step_ns", reloading.commit_step_ns).err());
    failures.extend(check_optimised("busy_map_tick_p99_ns", busy).err());
    assert!(failures.is_empty(), "{failures:#?}");
}

/// How many durable attempts `durable` times.
const ATTEMPTS: usize = 200;

/// `durable_answer_ms` (D141): a durable action to its released answer, against PostgreSQL. One bot in the world; each
/// attempt (`economy.attempt`, the development-only durable action) is timed from the MCP call to the bot reading the
/// held `gold`, which comes once the attempt's own save is stored: the immediate save, its write and the release.
/// Attempts follow each other (each waits for the last one's answer: a held answer makes the player busy). The p99,
/// in milliseconds. The swarm with every bot buying, selling and upgrading (`--economy`) comes with the upgrades.
#[test]
#[ignore = "starts the server binary; run optimised with `xtask bench`"]
fn durable() {
    let runtime = tokio();
    let scratch = runtime.block_on(ScratchDatabase::create()).unwrap();
    let url = scratch.url().to_owned();
    let live = Live::start(&runtime, &url, &synthetic_content(), 1, "durable");
    let accounts = live.bots(1);
    let config = live.swarm(accounts.clone());
    let mut client = runtime
        .block_on(testkit::swarm::enter_bot(&config, &accounts[0]))
        .unwrap();
    let mut times = Vec::with_capacity(ATTEMPTS);
    for _ in 0..ATTEMPTS {
        let started = Instant::now();
        live.call("economy.attempt", json!({ "delta": 1, "player": "Bot000" }));
        runtime
            .block_on(client.wait_for("gold", Duration::from_secs(5)))
            .expect("the held answer is released");
        times.push(started.elapsed().as_secs_f64() * 1000.0);
    }
    let audit = live.call("audit.check", json!({ "player": "Bot000" }));
    assert_eq!(audit["clean"], Value::Bool(true), "{audit}");
    assert_eq!(number(&audit["gold"]), ATTEMPTS as f64, "{audit}");
    runtime.block_on(client.close());
    drop(live);
    runtime.block_on(scratch.drop_database()).unwrap();
    times.sort_by(f64::total_cmp);
    report("durable_answer_p50_ms", times[ATTEMPTS / 2]);
    let p99 = times[(ATTEMPTS * 99).div_ceil(100) - 1];
    check_optimised("durable_answer_ms", p99).unwrap();
}

/// What the swarm's second phase measured.
struct UnderReloads {
    /// The shard step's p99 while the content was reloaded.
    step_p99_ns: f64,
    /// The longest commit step of a shard (swap and queue), over every reload.
    commit_step_ns: f64,
}

/// How often the second phase reloads the content.
const RELOAD_EVERY: Duration = Duration::from_secs(2);

/// The swarm's second phase (`docs/spec/toolkit/budgets.md` §7, D53): the bots patrol as in the first while the content
/// service applies, every [`RELOAD_EVERY`], an overlay that alternates between two versions of the town (its first
/// portal disabled, its music, a cell off the ring blocked) and none. Every reload is applied and settles on every
/// shard without a fault; no bot is lost, every walk is accepted (the blocked cell is off the ring), and the bots are
/// sent the portal's `gp` at each switch. The step p99 is read under that load, and every shard's commit step.
fn under_reloads(
    runtime: &tokio::runtime::Runtime,
    live: &Live,
    swarm: &Swarm,
    patrol: &Patrol,
    synthetic: &std::path::Path,
) -> UnderReloads {
    const PERIOD: Duration = Duration::from_millis(500);
    const ACTING: Duration = Duration::from_secs(10);
    let blocked = (20u16, 11u16);
    assert!(!patrol.ring.contains(&blocked), "the blocked cell is off the ring");
    let (portals_path, portals) = first_file(synthetic, "portals");
    let maps = std::fs::read_to_string(synthetic.join("maps/maps.toml")).unwrap();
    let drawing = std::fs::read_to_string(synthetic.join("drawings/1.txt")).unwrap();
    let mut rows: Vec<Vec<char>> = drawing.lines().map(|row| row.chars().collect()).collect();
    rows[usize::from(blocked.1)][usize::from(blocked.0)] = '#';
    let drawing: String = rows.iter().map(|row| row.iter().collect::<String>() + "\n").collect();
    let files = json!({
        portals_path.as_str(): first_portal_disabled(&portals),
        "maps/maps.toml": maps.replacen("music = 1\n", "music = 7\n", 1),
        "grids/1.txt": drawing,
    });

    let handled = |metrics: &Value| {
        let shard = &metrics["shards"][0];
        number(&shard["packets"]) + number(&shard["unknown_packets"])
    };
    live.call("metrics.reset", Value::Object(Map::new()));
    let baseline = live.call("metrics", Value::Object(Map::new()));
    let (packets, faults) = (handled(&baseline), number(&baseline["shards"][0]["faults"]));
    let before = swarm.report();
    let reload = || {
        let mut commit_steps = Vec::new();
        let started = Instant::now();
        let (mut on, mut reloads) = (false, 0u32);
        while started.elapsed() < ACTING {
            on = !on;
            reloads += 1;
            if on {
                live.call("content.overlay", json!({ "files": files }));
            } else {
                live.call("content.overlay", json!({ "clear": "yes" }));
            }
            commit_steps.extend(applied(&live.call("content.apply", json!({}))));
            let next = started + RELOAD_EVERY * reloads;
            std::thread::sleep(next.saturating_duration_since(Instant::now()));
        }
        if on {
            live.call("content.overlay", json!({ "clear": "yes" }));
            commit_steps.extend(applied(&live.call("content.apply", json!({}))));
            reloads += 1;
        }
        (commit_steps, reloads)
    };
    let (commit_steps, reloads) = std::thread::scope(|scope| {
        let reloader = scope.spawn(reload);
        runtime.block_on(swarm.act(Arc::new(patrol.clone()), PERIOD, ACTING));
        reloader.join().expect("the reloads")
    });
    let sent = swarm.report();
    let actions = sent.actions - before.actions;
    let planned = BOTS as f64 * ACTING.as_secs_f64() / PERIOD.as_secs_f64();
    report("reload_swarm_actions", actions as f64);
    report("reload_count", f64::from(reloads));
    assert!(
        actions as f64 >= planned * 0.9,
        "the swarm fell behind: {actions} of {planned}"
    );
    assert_eq!(sent.lost, 0, "no bot lost under reloads: {sent:?}");
    assert!(reloads >= 5, "a reload every 2 s: {reloads}");
    let deadline = Instant::now() + Duration::from_secs(5);
    let metrics = loop {
        let metrics = live.call("metrics", Value::Object(Map::new()));
        if handled(&metrics) - packets >= actions as f64 || Instant::now() > deadline {
            break metrics;
        }
        std::thread::sleep(Duration::from_millis(20));
    };
    let shard = &metrics["shards"][0];
    assert!(
        handled(&metrics) - packets >= actions as f64,
        "the shard handled every action: {metrics}"
    );
    assert_eq!(number(&shard["faults"]), faults, "no fault under reloads: {metrics}");
    assert_eq!(
        number(&shard["players"]),
        BOTS as f64,
        "every bot in the world: {metrics}"
    );
    let after = swarm.report();
    assert_eq!(
        after.teleports, before.teleports,
        "every walk accepted under reloads: {after:?}"
    );
    assert!(
        after.portals > before.portals,
        "the bots were sent the portal again: {after:?}"
    );
    assert_eq!(
        live.call("content.check", Value::Object(Map::new()))["violations"],
        json!([]),
        "the world agrees with the content"
    );
    UnderReloads {
        step_p99_ns: number(&shard["steps"]["p99_ns"]),
        commit_step_ns: commit_steps.into_iter().fold(0.0, f64::max),
    }
}

/// The swarm's third phase (plan "Budgets": the swarm with monsters, `busy_map_tick_p99_ns`): 200 hostile monsters of
/// kind 1 are put around the bots in the town (`monster.spawn`, 50 at a time), and the bots patrol as in the first
/// phase while the monsters notice, chase and attack them, every `mv` of theirs sent to the 100 bots. Each bot has a
/// pet in its team first (`mate.add`, the synthetic monster 1, standing where the bot was): the monsters take the
/// companions of the bots they notice as targets too, and the pets they kill go to the kennel (task 6.6). No bot is
/// lost, the shard keeps up with the walks, and no fault. The shard step's p99 under that load.
fn among_monsters(runtime: &tokio::runtime::Runtime, live: &Live, swarm: &Swarm, patrol: &Patrol) -> f64 {
    const PERIOD: Duration = Duration::from_millis(500);
    const ACTING: Duration = Duration::from_secs(10);
    for n in 0..BOTS {
        let answer = live.call("mate.add", json!({ "vnum": 1, "player": format!("Bot{n:03}") }));
        assert_eq!(answer["in_team"], true, "{answer}");
    }
    for n in 0..4 {
        let answer = live.call(
            "monster.spawn",
            json!({ "vnum": 1, "amount": 50, "player": format!("Bot{:03}", n * 25) }),
        );
        assert_eq!(answer["monsters"].as_array().map(Vec::len), Some(50), "{answer}");
    }
    std::thread::sleep(Duration::from_secs(1));
    live.call("metrics.reset", Value::Object(Map::new()));
    let before = swarm.report();
    runtime.block_on(swarm.act(Arc::new(patrol.clone()), PERIOD, ACTING));
    let sent = swarm.report();
    let actions = sent.actions - before.actions;
    let planned = BOTS as f64 * ACTING.as_secs_f64() / PERIOD.as_secs_f64();
    report("monsters_swarm_actions", actions as f64);
    assert!(
        actions as f64 >= planned * 0.9,
        "the swarm fell behind: {actions} of {planned}"
    );
    assert_eq!(sent.lost, 0, "no bot lost among monsters: {sent:?}");
    std::thread::sleep(Duration::from_secs(1));
    let metrics = live.call("metrics", Value::Object(Map::new()));
    let shard = &metrics["shards"][0];
    assert_eq!(number(&shard["faults"]), 0.0, "no fault among monsters: {metrics}");
    let received = swarm.report().received - before.received;
    report("monsters_swarm_received", received as f64);
    number(&shard["steps"]["p99_ns"])
}

/// An apply's report: applied, every shard settled without a fault; each shard's commit step, in nanoseconds.
fn applied(report: &Value) -> Vec<f64> {
    assert_eq!(report["result"], "applied", "{report}");
    for shard in report["shards"].as_array().expect("the shards") {
        assert_eq!(shard["state"], "settled", "{report}");
        assert_eq!(shard["faults"], 0, "{report}");
    }
    report["timings_us"]["shard_steps"]
        .as_array()
        .expect("the shards' steps")
        .iter()
        .map(|step| number(step) * 1000.0)
        .collect()
}
