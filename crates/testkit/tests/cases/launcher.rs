//! `NoS0577`: the launcher login with an issued code (`docs/spec/connection/login.md`, "Launcher login").

use crate::support::{CLOSE_WAIT, both_backends, server, server_with};
use lobby::{DEFAULT_CODE_LIFETIME, issue_launcher_code};
use packets::handshake::LAUNCHER_PASSWORD;
use packets::login::LoginRefusal;
use persistence::{NewBan, Repositories, Timestamp};
use proto::Region;
use std::time::Duration;
use testkit::client::{self, ChannelClient, LoginAnswer};

both_backends!(
    a_code_signs_in_with_the_clients_region,
    a_code_signs_in_again_within_its_window,
    an_unknown_or_unreadable_code_cannot_connect,
    an_expired_code_cannot_connect,
    the_launcher_login_checks_ban_maintenance_and_version,
    the_placeholder_password_needs_a_launcher_login,
);

const VERSION: &str = "0.9.3.3207";

async fn a_code_signs_in_with_the_clients_region(repos: Repositories) {
    let server = server(repos.clone()).await;
    let id = server.account("alice", "secret").await;
    let code = issue_launcher_code(repos.accounts.as_ref(), id, DEFAULT_CODE_LIFETIME)
        .await
        .unwrap();
    let line = client::launcher_login(&code, Region::German, VERSION);
    let granted = client::login(server.login_addr(), &line)
        .await
        .unwrap()
        .granted()
        .unwrap();
    assert_eq!(granted.region, Region::German);
    assert_eq!(granted.account, "alice");
    // The launcher login's counts have all 60 zeros.
    assert_eq!(granted.line.matches("-99 0").count(), 60);
    let mut channel = ChannelClient::connect(
        server.channel_addr(1),
        granted.key,
        "alice",
        LAUNCHER_PASSWORD,
        granted.region,
    )
    .await
    .unwrap();
    assert!(channel.character_list().await.unwrap().is_empty());
}

async fn a_code_signs_in_again_within_its_window(repos: Repositories) {
    let server = server(repos.clone()).await;
    let id = server.account("alice", "secret").await;
    let code = issue_launcher_code(repos.accounts.as_ref(), id, DEFAULT_CODE_LIFETIME)
        .await
        .unwrap();
    let line = client::launcher_login(&code, Region::English, VERSION);
    for _ in 0..2 {
        assert!(matches!(
            client::login(server.login_addr(), &line).await.unwrap(),
            LoginAnswer::Granted(_)
        ));
    }
}

async fn an_unknown_or_unreadable_code_cannot_connect(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let refused = LoginAnswer::Refused(LoginRefusal::CantConnect);
    let unknown = client::launcher_login("00000000-0000-0000-0000-000000000000", Region::English, VERSION);
    assert_eq!(client::login(server.login_addr(), &unknown).await.unwrap(), refused);
    for token in ["ABC", "ZZ", "2020"] {
        let line = format!("NoS0577 {token} 9e2b8a4b 003662BF 0\u{b}{VERSION} 0 C7D2503BB");
        assert_eq!(
            client::login(server.login_addr(), &line).await.unwrap(),
            refused,
            "{token}"
        );
    }
}

async fn an_expired_code_cannot_connect(repos: Repositories) {
    let server = server(repos.clone()).await;
    let id = server.account("alice", "secret").await;
    let code = issue_launcher_code(repos.accounts.as_ref(), id, Duration::ZERO)
        .await
        .unwrap();
    let line = client::launcher_login(&code, Region::English, VERSION);
    assert_eq!(
        client::login(server.login_addr(), &line).await.unwrap(),
        LoginAnswer::Refused(LoginRefusal::CantConnect)
    );
}

async fn the_launcher_login_checks_ban_maintenance_and_version(repos: Repositories) {
    let server = server_with(repos.clone(), |c| c.client_version = Some(VERSION.into())).await;
    let id = server.account("alice", "secret").await;
    let code = issue_launcher_code(repos.accounts.as_ref(), id, DEFAULT_CODE_LIFETIME)
        .await
        .unwrap();
    let old = client::launcher_login(&code, Region::English, "0.9.3.3000");
    assert_eq!(
        client::login(server.login_addr(), &old).await.unwrap(),
        LoginAnswer::Refused(LoginRefusal::OldClient)
    );
    let line = client::launcher_login(&code, Region::English, VERSION);
    server.lobby.set_maintenance(true);
    assert_eq!(
        client::login(server.login_addr(), &line).await.unwrap(),
        LoginAnswer::Refused(LoginRefusal::Maintenance)
    );
    server.lobby.set_maintenance(false);
    repos
        .accounts
        .add_ban(NewBan {
            account: id,
            reason: "test".into(),
            issued_by: "tests".into(),
            starts_at: Timestamp::now(),
            ends_at: None,
        })
        .await
        .unwrap();
    assert_eq!(
        client::login(server.login_addr(), &line).await.unwrap(),
        LoginAnswer::Refused(LoginRefusal::Banned)
    );
}

async fn the_placeholder_password_needs_a_launcher_login(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    let mut channel = ChannelClient::connect(
        server.channel_addr(1),
        granted.key,
        "alice",
        LAUNCHER_PASSWORD,
        Region::English,
    )
    .await
    .unwrap();
    assert!(channel.closed_within(CLOSE_WAIT).await);
}
