//! The live rung: the real `server` binary on a scratch PostgreSQL database and the synthetic content, driven by the
//! headless client into the world.
//!
//! Ignored by default (it starts processes and needs free ports); run it with
//! `cargo nextest run -p server --run-ignored only` (`docs/spec/connection/sessions.md`, "Live check").

use packets::movement::Teleported;
use packets::world::map::{ClientMap, MapArrival};
use persistence::scratch::{ScratchDatabase, admin_url};
use std::io::Write;
use std::net::{SocketAddr, TcpListener};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use testkit::client::{self, ChannelClient, LoginAnswer};

const SERVER: &str = env!("CARGO_BIN_EXE_server");

/// The centre of the synthetic content's start point (`synthetic-content/world.toml`): a new character starts at most
/// two cells from it on each axis.
const START: (u16, u16) = (12, 6);

/// A free loopback port (released at once: a small race with other processes, acceptable for an ignored test).
fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// The scratch database's URL: the administration URL with the database replaced.
fn database_url(name: &str) -> String {
    let admin = admin_url();
    match admin.split_once('?') {
        Some((base, query)) => format!(
            "{}/{name}?{query}",
            base.trim_end_matches(|c| c != '/').trim_end_matches('/')
        ),
        None => format!("{}/{name}", admin.trim_end_matches(|c| c != '/').trim_end_matches('/')),
    }
}

struct Killed(Child);

impl Drop for Killed {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// Starts `server run` with `config`; its log, line by line, is also shown as the test's own output.
fn start(config: &std::path::Path) -> (Killed, Receiver<String>) {
    let mut child = Command::new(SERVER)
        .args(["run", "--config"])
        .arg(config)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    let log = child.stderr.take().unwrap();
    let (lines, log_rx) = std::sync::mpsc::channel::<String>();
    std::thread::spawn(move || {
        for line in std::io::BufRead::lines(std::io::BufReader::new(log)).map_while(Result::ok) {
            eprintln!("{line}");
            if lines.send(line).is_err() {
                break;
            }
        }
    });
    (Killed(child), log_rx)
}

/// Stops the server as an operator does (SIGTERM) and checks it stopped in order: the world saved everyone.
fn stop(server: Killed, log: &Receiver<String>) {
    stop_seeing(server, log, &[]);
}

/// Stops the server with SIGTERM; `seen` must be logged, in order, before the world reports it stopped.
fn stop_seeing(mut server: Killed, log: &Receiver<String>, seen: &[&str]) -> Vec<String> {
    let pid = server.0.id().to_string();
    assert!(Command::new("kill").args(["-TERM", &pid]).status().unwrap().success());
    let lines = seen.iter().map(|text| log_line(log, text)).collect();
    log_line(log, "world stopped");
    let status = server.0.wait().unwrap();
    assert!(status.success(), "{status}");
    lines
}

/// Waits for a line of the server's log that contains `text`, at most 20 s.
fn log_line(log: &Receiver<String>, text: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let wait = deadline.saturating_duration_since(Instant::now());
        match log.recv_timeout(wait) {
            Ok(line) if line.contains(text) => return line,
            Ok(_) => {}
            Err(_) => panic!("no `{text}` in the server's log"),
        }
    }
}

async fn wait_for_port(addr: SocketAddr) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while tokio::net::TcpStream::connect(addr).await.is_err() {
        assert!(Instant::now() < deadline, "the server did not start");
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
}

/// Signs in with the launcher code (it signs in again for hours) and enters the first channel with the launcher's
/// placeholder; returns the client and its character list.
async fn enter_channel(login: SocketAddr, code: &str) -> (ChannelClient, Vec<String>) {
    let line = client::launcher_login(code, proto::Region::English, "0.9.3.3207");
    let granted = client::login(login, &line).await.unwrap().granted().unwrap();
    let channel_addr = SocketAddr::from(([127, 0, 0, 1], granted.channels[0].port));
    let mut client = ChannelClient::connect(
        channel_addr,
        granted.key,
        "alice",
        packets::handshake::LAUNCHER_PASSWORD,
        granted.region,
    )
    .await
    .unwrap();
    let list = client.character_list().await.unwrap();
    (client, list)
}

/// Waits for the map join's `at` and `c_map`; returns `at`.
async fn on_map(client: &mut ChannelClient) -> MapArrival {
    let at = client.wait_for("at", Duration::from_secs(20)).await.unwrap();
    let at: MapArrival = client::decode(&at).unwrap();
    let c_map = client.wait_for("c_map", Duration::from_secs(20)).await.unwrap();
    assert!(client::decode::<ClientMap>(&c_map).unwrap().entering);
    at
}

#[test]
#[ignore = "starts the server binary; run with --run-ignored only"]
fn the_binary_takes_the_headless_client_onto_a_map() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let scratch = runtime.block_on(ScratchDatabase::create()).unwrap();
    let url = database_url(scratch.name());
    let (login, channel) = (free_port(), free_port());
    let dir = std::env::temp_dir().join(format!("nosvibe-live-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let config = dir.join("server.toml");
    std::fs::write(
        &config,
        format!(
            "[server]\nname = \"Live\"\nlog = \"debug\"\nclient_version = \"0.9.3.3207\"\n\
             [login]\nbind = \"127.0.0.1:{login}\"\n\
             [[channels]]\nid = 1\nbind = \"127.0.0.1:{channel}\"\npublic_address = \"127.0.0.1\"\n\
             [database]\nurl = \"{url}\"\n\
             [world]\ncontent = \"{content}\"\nseed = 1\n",
            content = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../synthetic-content")
                .display()
        ),
    )
    .unwrap();

    let mut create = Command::new(SERVER)
        .args(["account", "create", "alice", "--config"])
        .arg(&config)
        .stdin(Stdio::piped())
        .spawn()
        .unwrap();
    create.stdin.take().unwrap().write_all(b"secret\n").unwrap();
    assert!(create.wait().unwrap().success());
    let token = Command::new(SERVER)
        .args(["token", "issue", "alice", "--config"])
        .arg(&config)
        .output()
        .unwrap();
    assert!(token.status.success());
    let code = String::from_utf8(token.stdout).unwrap().trim().to_owned();

    let login_addr = SocketAddr::from(([127, 0, 0, 1], login));
    let (server, log) = start(&config);
    let first = runtime.block_on(async {
        wait_for_port(login_addr).await;
        // An old client is refused, the pinned one gets in.
        let old = client::launcher_login(&code, proto::Region::English, "0.9.3.3000");
        assert_eq!(
            client::login(login_addr, &old).await.unwrap(),
            LoginAnswer::Refused(packets::login::LoginRefusal::OldClient)
        );
        let (mut client, list) = enter_channel(login_addr, &code).await;
        assert!(list.is_empty());
        client.send("Char_NEW Live 0 0 0 0").await.unwrap();
        assert_eq!(client.character_list().await.unwrap().len(), 1);
        client.enter_world(0).await.unwrap();
        // The world took the selected character...
        let entered = log_line(&log, "character entered the world");
        assert!(entered.contains("channel=1"), "{entered}");
        // ...and put it on a map of the synthetic content: `at` names the map and the cell, `c_map` its name.
        let at = on_map(&mut client).await;
        assert_eq!(at.map, ids::MapId::new(1), "a new character starts in the town: {at:?}");
        // It walks to the start point's centre, at most two cells away on each axis (accepted: `cond`), then far
        // off the map (refused: `tp` back to the centre), at an adventurer's speed (`movement.md` §2).
        let (x, y) = START;
        client.walk(x, y, 14).await.unwrap();
        client.wait_for("cond", Duration::from_secs(5)).await.unwrap();
        client.walk(x + 100, y, 14).await.unwrap();
        let back = client.wait_for("tp", Duration::from_secs(5)).await.unwrap();
        let back: Teleported = client::decode(&back).unwrap();
        assert_eq!((back.x, back.y), START, "put back where it walked to");
        // The connection stays open.
        assert!(!client.closed_within(Duration::from_millis(500)).await);
        (MapArrival { x, y, ..at }, client)
    });
    let (first, mut client) = first;
    // A graceful stop (SIGTERM) while the client is still in the world: the stop ends its connection, and the exit
    // it brings saves the character before the database closes (`saves.md` §7). The database holds the place the
    // client walked to, under a save version...
    let left = stop_seeing(server, &log, &["character left the world"]);
    assert!(
        left[0].contains("final_save=Some("),
        "the stop's exit saved: {}",
        left[0]
    );
    runtime.block_on(async {
        assert!(
            client.closed_within(Duration::from_secs(5)).await,
            "the stop ended the connection"
        );
        client.close().await;
    });
    let stored = runtime.block_on(async {
        let repos = scratch.database().repositories();
        let login = persistence::LoginName::new("alice").unwrap();
        let account = repos.accounts.find_by_login(&login).await.unwrap().unwrap();
        repos
            .characters
            .character_in_slot(account.id, ids::CharacterSlot::new(0))
            .await
            .unwrap()
            .unwrap()
    });
    assert!(stored.save_version > 0, "the world saved the character: {stored:?}");
    let at = stored.stats.position;
    assert_eq!((at.map, at.x, at.y), (first.map, first.x, first.y));
    // ...and after a restart it stands where it stood.
    let (server, log) = start(&config);
    runtime.block_on(async {
        wait_for_port(login_addr).await;
        let (mut client, list) = enter_channel(login_addr, &code).await;
        assert_eq!(list.len(), 1);
        client.enter_world(0).await.unwrap();
        let at = on_map(&mut client).await;
        assert_eq!((at.map, at.x, at.y), (first.map, first.x, first.y));
        client.close().await;
    });
    stop(server, &log);
    runtime.block_on(scratch.drop_database()).unwrap();
    let _ = std::fs::remove_dir_all(dir);
}
