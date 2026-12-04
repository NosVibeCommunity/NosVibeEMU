//! The live rung: the real `server` binary on a scratch PostgreSQL database and the synthetic content, driven by the
//! headless client into the world.
//!
//! Ignored by default (it starts processes and needs free ports); run it with
//! `cargo nextest run -p server --run-ignored only` (`docs/spec/connection/sessions.md`, "Live check").

use packets::world::map::{ClientMap, MapArrival};
use persistence::scratch::{ScratchDatabase, admin_url};
use std::io::Write;
use std::net::{SocketAddr, TcpListener};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};
use testkit::client::{self, ChannelClient, LoginAnswer};

const SERVER: &str = env!("CARGO_BIN_EXE_server");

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

/// Waits for a line of the server's log that contains `text`, at most 20 s; no line up to it may contain `secret`.
fn log_line_without(log: &Receiver<String>, text: &str, secret: &str) -> String {
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let wait = deadline.saturating_duration_since(Instant::now());
        match log.recv_timeout(wait) {
            Ok(line) => {
                assert!(!line.contains(secret), "the log shows a secret: {line}");
                if line.contains(text) {
                    return line;
                }
            }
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
        // The connection stays open.
        assert!(!client.closed_within(Duration::from_millis(500)).await);
        (at, client)
    });
    let (first, mut client) = first;
    // A graceful stop (SIGTERM) while the client is still in the world: the stop ends its connection, and the exit
    // it brings saves the character before the database closes (`saves.md` §7). The database holds the place the
    // client was shown, under a save version (a restart alone would place a new character on the same cell again,
    // with the same seed, saved or not)...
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

const CONTROL_TOKEN: &str = "live-test-token-0123456789abcdef0123";

/// `server control <command> [<json>]` against the running server; its standard output, and whether it succeeded.
fn control(config: &std::path::Path, command: &str, arguments: Option<&str>) -> (bool, String) {
    let mut call = Command::new(SERVER);
    call.args(["control", "--config"]).arg(config).arg("--").arg(command);
    if let Some(arguments) = arguments {
        call.arg(arguments);
    }
    // The token from the environment, as an operator would set it.
    let output = call
        .env(server::config::CONTROL_TOKEN_VAR, CONTROL_TOKEN)
        .output()
        .unwrap();
    let text = if output.status.success() {
        output.stdout
    } else {
        output.stderr
    };
    (
        output.status.success(),
        String::from_utf8(text).unwrap().trim().to_owned(),
    )
}

/// The toolkit's commands on the binary (`docs/spec/toolkit/commands.md`): a development server with MCP; a fixture
/// through `server control`, the headless client in the world with it, a `$` line, a log line waited for, a teleport.
#[test]
#[ignore = "starts the server binary; run with --run-ignored only"]
fn the_binary_serves_commands_over_mcp_and_in_game() {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .unwrap();
    let scratch = runtime.block_on(ScratchDatabase::create()).unwrap();
    let url = database_url(scratch.name());
    let (login, channel, mcp) = (free_port(), free_port(), free_port());
    let dir = std::env::temp_dir().join(format!("nosvibe-live-mcp-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let config = dir.join("server.toml");
    std::fs::write(
        &config,
        format!(
            "[server]\nname = \"Live\"\nlog = \"trace\"\nmode = \"development\"\n\
             [login]\nbind = \"127.0.0.1:{login}\"\n\
             [[channels]]\nid = 1\nbind = \"127.0.0.1:{channel}\"\npublic_address = \"127.0.0.1\"\n\
             [database]\nurl = \"{url}\"\n\
             [world]\ncontent = \"{content}\"\nseed = 1\n\
             [control]\nmcp_bind = \"127.0.0.1:{mcp}\"\n",
            content = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                .join("../../synthetic-content")
                .display()
        ),
    )
    .unwrap();

    // Without a token the server does not start.
    let refused = Command::new(SERVER)
        .args(["run", "--config"])
        .arg(&config)
        .env_remove(server::config::CONTROL_TOKEN_VAR)
        .output()
        .unwrap();
    assert!(!refused.status.success());
    assert!(String::from_utf8_lossy(&refused.stderr).contains("token"));

    let (server, log) = {
        let mut child = Command::new(SERVER)
            .args(["run", "--config"])
            .arg(&config)
            .env(server::config::CONTROL_TOKEN_VAR, CONTROL_TOKEN)
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let stderr = child.stderr.take().unwrap();
        let (lines, log_rx) = std::sync::mpsc::channel::<String>();
        std::thread::spawn(move || {
            for line in std::io::BufRead::lines(std::io::BufReader::new(stderr)).map_while(Result::ok) {
                eprintln!("{line}");
                if lines.send(line).is_err() {
                    break;
                }
            }
        });
        (Killed(child), log_rx)
    };
    log_line(&log, "MCP listening");
    let login_addr = SocketAddr::from(([127, 0, 0, 1], login));
    runtime.block_on(wait_for_port(login_addr));

    let fixture = r#"{"fixture": {"account": "gm", "password": "secret", "role": "gm",
        "characters": [{"slot": 0, "name": "Keeper", "map": 2, "x": 3, "y": 10}]}}"#;
    let (ok, applied) = control(&config, "fixture.apply", Some(fixture));
    assert!(ok, "{applied}");
    let (ok, players) = control(&config, "players_list", None);
    assert!(ok && players == "[]", "{players}");
    let (ok, listed) = control(&config, "", None);
    assert!(!ok, "{listed}");
    // Council L2: the fixture without the command's name is refused without repeating it (its password).
    let (ok, refused) = control(&config, fixture, None);
    assert!(
        !ok && refused.contains("no such tool") && !refused.contains("secret"),
        "{refused}"
    );

    runtime.block_on(async {
        let line = client::password_login("gm", "secret", None);
        let granted = client::login(login_addr, &line).await.unwrap().granted().unwrap();
        let channel_addr = SocketAddr::from(([127, 0, 0, 1], granted.channels[0].port));
        let mut client = ChannelClient::connect(channel_addr, granted.key, "gm", "secret", granted.region)
            .await
            .unwrap();
        assert_eq!(client.character_list().await.unwrap().len(), 1);
        client.enter_world(0).await.unwrap();
        let at = on_map(&mut client).await;
        assert_eq!((at.map.get(), at.x, at.y), (2, 3, 10));

        // A log line printed already, by its number.
        let (ok, entered) = control(&config, "wait.log", Some(r#"{"text": "entered", "after": 0}"#));
        assert!(ok && entered.contains("entered the world"), "{entered}");

        // A `$` line (`$tp <x> <y>`, on its map): answered in the chat, green.
        client.send("$tp 5 10").await.unwrap();
        assert!(
            client
                .wait_for("tp", Duration::from_secs(20))
                .await
                .unwrap()
                .ends_with(" 5 10 0")
        );
        let say = client.wait_for("say", Duration::from_secs(20)).await.unwrap();
        assert!(
            say.starts_with("say 1 ") && say.split(' ').nth(3) == Some("12"),
            "{say}"
        );

        // Council G3: a `$` line's arguments (here a fixture's password) are in neither the wire log (on at `trace`)
        // nor a capture: the command's name only.
        let (ok, _) = control(
            &config,
            "packets.capture",
            Some(r#"{"player": "keeper", "action": "start"}"#),
        );
        assert!(ok);
        client
            .send(r#"$fixture.apply {"account":"other","password":"hunter22"}"#)
            .await
            .unwrap();
        let wire = log_line_without(&log, "$fixture.apply", "hunter22");
        assert!(wire.contains("secret not shown"), "{wire}");
        let (ok, captured) = control(&config, "packets.capture", Some(r#"{"player": "keeper"}"#));
        assert!(ok && captured.contains(r#""$fixture.apply""#), "{captured}");
        assert!(!captured.contains("hunter22"), "{captured}");

        let (ok, inspected) = control(&config, "player.inspect", Some(r#"{"player": "keeper"}"#));
        assert!(ok && inspected.contains(r#""x":5"#), "{inspected}");
        // A command error: the answer on standard error, a failure.
        let (ok, refused) = control(
            &config,
            "player.teleport",
            Some(r#"{"player": "keeper", "map": 2, "x": 0, "y": 0}"#),
        );
        assert!(!ok && refused.contains("not walkable"), "{refused}");
        client.close().await;
    });
    stop(server, &log);
    runtime.block_on(scratch.drop_database()).unwrap();
    let _ = std::fs::remove_dir_all(dir);
}
