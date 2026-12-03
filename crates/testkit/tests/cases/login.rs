//! `NoS0575`: every answer of the password login (`docs/spec/connection/login.md`).

use crate::support::{CLOSE_WAIT, both_backends, server, server_with};
use net::RateLimit;
use packets::login::LoginRefusal;
use persistence::{AccountStatus, NewBan, Repositories, Role, Timestamp};
use proto::Region;
use std::time::Duration;
use testkit::client::{self, ChannelClient, LoginAnswer};
use tokio::io::AsyncReadExt;
use tokio::net::TcpStream;

both_backends!(
    the_server_list_names_every_channel,
    a_wrong_password_or_name_is_refused_alike,
    a_banned_account_is_refused,
    an_account_not_active_cannot_connect,
    maintenance_lets_in_trial_game_masters_only,
    the_password_login_does_not_check_the_version,
    an_account_on_a_channel_is_already_connected,
    a_new_login_replaces_a_waiting_session,
    no_channel_reads_as_maintenance,
    too_many_attempts_cannot_connect,
    a_line_that_is_no_login_gets_no_answer,
    a_silent_connection_is_closed,
);

async fn the_server_list_names_every_channel(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    assert_eq!(granted.region, Region::English);
    assert_eq!(granted.account, "alice");
    // The password login's counts end with 59 zeros (packets spec, `NsTeST`).
    assert!(
        granted.line.starts_with("NsTeST  0 alice 2 -99 0 -99 0 "),
        "{}",
        granted.line
    );
    assert_eq!(granted.line.matches("-99 0").count(), 59);
    assert_eq!(granted.channels.len(), 2);
    for (listed, n) in granted.channels.iter().zip(1..) {
        assert_eq!(listed.addr, "127.0.0.1");
        assert_eq!(listed.port, server.channel_addr(n).port());
        assert_eq!(listed.channel, n);
        assert_eq!(listed.load, 0);
        assert_eq!(listed.server_name, "Test^Server");
    }
    assert!(granted.line.ends_with(" -1:-1:-1:10000.10000.1"));
}

async fn a_wrong_password_or_name_is_refused_alike(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let wrong = LoginAnswer::Refused(LoginRefusal::WrongCredentials);
    assert_eq!(server.login("alice", "Secret").await.unwrap(), wrong);
    assert_eq!(server.login("nobody", "secret").await.unwrap(), wrong);
    // Login names match their exact spelling.
    assert_eq!(server.login("Alice", "secret").await.unwrap(), wrong);
    // A password field that is no SHA-512 digest.
    let line = "NoS0575 4747434 alice 1234 9e2b8a4b-9b8f-4c5c-a5b6-3a2f6f6f3a1c";
    assert_eq!(client::login(server.login_addr(), line).await.unwrap(), wrong);
    // The digest in lower case is the same password (the reference server compares without case).
    let lower = client::password_login("alice", "secret", None)
        .to_lowercase()
        .replace("nos0575", "NoS0575");
    assert!(matches!(
        client::login(server.login_addr(), &lower).await.unwrap(),
        LoginAnswer::Granted(_)
    ));
}

async fn a_banned_account_is_refused(repos: Repositories) {
    let server = server(repos.clone()).await;
    let id = server.account("alice", "secret").await;
    let now = Timestamp::now();
    repos
        .accounts
        .add_ban(NewBan {
            account: id,
            reason: "test".into(),
            issued_by: "tests".into(),
            starts_at: now,
            ends_at: None,
        })
        .await
        .unwrap();
    assert_eq!(
        server.login("alice", "secret").await.unwrap(),
        LoginAnswer::Refused(LoginRefusal::Banned)
    );
    // The credentials are checked first: a wrong password reads as one.
    assert_eq!(
        server.login("alice", "wrong").await.unwrap(),
        LoginAnswer::Refused(LoginRefusal::WrongCredentials)
    );
    repos.accounts.lift_bans(id, "over", Timestamp::now()).await.unwrap();
    assert!(matches!(
        server.login("alice", "secret").await.unwrap(),
        LoginAnswer::Granted(_)
    ));
}

async fn an_account_not_active_cannot_connect(repos: Repositories) {
    let server = server(repos).await;
    server
        .account_with("new", "secret", Role::Player, AccountStatus::Unconfirmed)
        .await;
    server
        .account_with("gone", "secret", Role::Player, AccountStatus::Closed)
        .await;
    let refused = LoginAnswer::Refused(LoginRefusal::CantConnect);
    assert_eq!(server.login("new", "secret").await.unwrap(), refused);
    assert_eq!(server.login("gone", "secret").await.unwrap(), refused);
}

async fn maintenance_lets_in_trial_game_masters_only(repos: Repositories) {
    let server = server_with(repos, |c| c.maintenance = true).await;
    server.account("player", "secret").await;
    server
        .account_with("moderator", "secret", Role::Moderator, AccountStatus::Active)
        .await;
    server
        .account_with("trial", "secret", Role::TrialGameMaster, AccountStatus::Active)
        .await;
    let maintenance = LoginAnswer::Refused(LoginRefusal::Maintenance);
    assert_eq!(server.login("player", "secret").await.unwrap(), maintenance);
    assert_eq!(server.login("moderator", "secret").await.unwrap(), maintenance);
    assert!(matches!(
        server.login("trial", "secret").await.unwrap(),
        LoginAnswer::Granted(_)
    ));
    server.lobby.set_maintenance(false);
    assert!(matches!(
        server.login("player", "secret").await.unwrap(),
        LoginAnswer::Granted(_)
    ));
}

async fn the_password_login_does_not_check_the_version(repos: Repositories) {
    // The reference server's password login never reads the client data, so a pinned version does not apply to it
    // (login spec §4). The lines are in the client's own layouts (client notes: `NoS0575 {int} {str} {str} NONE {str}
    // {int} {str} 0 {str}` and the short `NoS0575 {int} {str} {str} NONE {str}`).
    let server = server_with(repos, |c| c.client_version = Some("0.9.3.3207".into())).await;
    server.account("alice", "secret").await;
    for version in [Some("0.9.3.3206"), Some("0.9.3.3207"), None] {
        let line = client::password_login("alice", "secret", version);
        assert!(
            matches!(
                client::login(server.login_addr(), &line).await.unwrap(),
                LoginAnswer::Granted(_)
            ),
            "{line}"
        );
    }
    // The credentials still decide.
    let wrong = client::password_login("alice", "wrong", Some("0.9.3.3207"));
    assert_eq!(
        client::login(server.login_addr(), &wrong).await.unwrap(),
        LoginAnswer::Refused(LoginRefusal::WrongCredentials)
    );
}

async fn an_account_on_a_channel_is_already_connected(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let (client, _) = server.enter("alice", "secret").await.unwrap();
    assert_eq!(
        server.login("alice", "secret").await.unwrap(),
        LoginAnswer::Refused(LoginRefusal::AlreadyConnected)
    );
    // Leaving the channel ends the session.
    client.close().await;
    let deadline = tokio::time::Instant::now() + CLOSE_WAIT;
    loop {
        match server.login("alice", "secret").await.unwrap() {
            LoginAnswer::Granted(_) => break,
            other => assert!(tokio::time::Instant::now() < deadline, "still {other:?}"),
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

async fn a_new_login_replaces_a_waiting_session(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let first = server.login("alice", "secret").await.unwrap().granted().unwrap();
    let second = server.login("alice", "secret").await.unwrap().granted().unwrap();
    assert_ne!(first.key, second.key);
    let mut stale = ChannelClient::connect(server.channel_addr(1), first.key, "alice", "secret", Region::English)
        .await
        .unwrap();
    assert!(stale.closed_within(CLOSE_WAIT).await);
    let (_client, list) = server.enter_with(&second, "alice", "secret", 1).await.unwrap();
    assert!(list.is_empty());
}

async fn no_channel_reads_as_maintenance(repos: Repositories) {
    let server = server_with(repos, |c| c.channels.clear()).await;
    server.account("alice", "secret").await;
    assert_eq!(
        server.login("alice", "secret").await.unwrap(),
        LoginAnswer::Refused(LoginRefusal::Maintenance)
    );
}

async fn too_many_attempts_cannot_connect(repos: Repositories) {
    let server = server_with(repos, |c| {
        c.limits.login_attempts = RateLimit {
            burst: 2,
            refill: Duration::from_secs(3600),
        };
    })
    .await;
    server.account("alice", "secret").await;
    let wrong = LoginAnswer::Refused(LoginRefusal::WrongCredentials);
    assert_eq!(server.login("alice", "wrong").await.unwrap(), wrong);
    assert_eq!(server.login("alice", "wrong").await.unwrap(), wrong);
    // Even the right password, until the address's attempts refill.
    assert_eq!(
        server.login("alice", "secret").await.unwrap(),
        LoginAnswer::Refused(LoginRefusal::CantConnect)
    );
}

async fn a_line_that_is_no_login_gets_no_answer(repos: Repositories) {
    let server = server(repos).await;
    assert_eq!(
        client::login(server.login_addr(), "hello there").await.unwrap(),
        LoginAnswer::Nothing
    );
    // A login packet missing its fields.
    assert_eq!(
        client::login(server.login_addr(), "NoS0575 1 alice").await.unwrap(),
        LoginAnswer::Nothing
    );
}

async fn a_silent_connection_is_closed(repos: Repositories) {
    let server = server_with(repos, |c| c.timeouts.login = Duration::from_millis(200)).await;
    let mut stream = TcpStream::connect(server.login_addr()).await.unwrap();
    let mut buf = Vec::new();
    let read = tokio::time::timeout(CLOSE_WAIT, stream.read_to_end(&mut buf)).await;
    assert!(matches!(read, Ok(Ok(0))), "{read:?}");
}
