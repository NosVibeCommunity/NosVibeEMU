//! The live rung: the real `server` binary on a scratch PostgreSQL database, driven by the headless client.
//!
//! Ignored by default (it starts processes and needs free ports); run it with
//! `cargo nextest run -p server --run-ignored only` (`docs/spec/connection/sessions.md`, "Live check").

use persistence::scratch::{ScratchDatabase, admin_url};
use std::io::Write;
use std::net::{SocketAddr, TcpListener};
use std::process::{Child, Command, Stdio};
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

#[test]
#[ignore = "starts the server binary; run with --run-ignored only"]
fn the_binary_serves_the_headless_client_to_game_start() {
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
             [database]\nurl = \"{url}\"\n"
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

    let mut child = Command::new(SERVER)
        .args(["run", "--config"])
        .arg(&config)
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    // The server's log, line by line, also shown as the test's own output.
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
    let server = Killed(child);
    let login_addr = SocketAddr::from(([127, 0, 0, 1], login));
    runtime.block_on(async {
        let deadline = Instant::now() + Duration::from_secs(20);
        while tokio::net::TcpStream::connect(login_addr).await.is_err() {
            assert!(Instant::now() < deadline, "the server did not start");
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        // An old client is refused, the pinned one gets in.
        let old = client::launcher_login(&code, proto::Region::English, "0.9.3.3000");
        assert_eq!(
            client::login(login_addr, &old).await.unwrap(),
            LoginAnswer::Refused(packets::login::LoginRefusal::OldClient)
        );
        let line = client::launcher_login(&code, proto::Region::English, "0.9.3.3207");
        let granted = client::login(login_addr, &line).await.unwrap().granted().unwrap();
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
        assert!(client.character_list().await.unwrap().is_empty());
        client.send("Char_NEW Live 0 0 0 0").await.unwrap();
        assert_eq!(client.character_list().await.unwrap().len(), 1);
        client.send("select 0").await.unwrap();
        assert_eq!(client.recv().await.unwrap(), "OK");
        client.send("game_start").await.unwrap();
        // The world (the server's stub until Phase 2) took the selected character...
        let deadline = Instant::now() + Duration::from_secs(20);
        let entered = loop {
            let wait = deadline.saturating_duration_since(Instant::now());
            match log_rx.recv_timeout(wait) {
                Ok(line) if line.contains("world (stub): character entered") => break line,
                Ok(_) => {}
                Err(_) => panic!("no world entry in the server's log"),
            }
        };
        assert!(entered.contains("Live"), "{entered}");
        // ...and the connection stays open.
        assert!(!client.closed_within(Duration::from_millis(500)).await);
        client.close().await;
    });
    drop(server);
    runtime.block_on(scratch.drop_database()).unwrap();
    let _ = std::fs::remove_dir_all(dir);
}
