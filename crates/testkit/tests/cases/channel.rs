//! The channel handshake (`docs/spec/connection/sessions.md`, "Channel handshake").

use crate::support::{CLOSE_WAIT, both_backends, server, server_with};
use net::RateLimit;
use persistence::{AccountStatus, NewBan, Repositories, Role, Timestamp};
use proto::Region;
use proto::channel::SessionKey;
use std::time::Duration;
use testkit::client::{ChannelClient, ClientError};

both_backends!(
    the_handshake_opens_the_character_screen,
    the_session_line_may_carry_more_after_a_backslash,
    an_unknown_key_closes,
    the_account_line_must_name_the_sessions_account,
    a_wrong_password_closes,
    a_key_works_once,
    an_expired_key_closes,
    a_full_channel_takes_only_moderators,
    maintenance_and_bans_are_checked_again,
    a_silent_handshake_is_closed,
    keepalives_hold_an_idle_connection_open,
    too_many_password_attempts_close,
    the_load_counts_the_sessions_on_the_channel,
    an_account_and_password_like_a_keepalive_enter,
);

async fn the_handshake_opens_the_character_screen(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let (_client, list) = server.enter("alice", "secret").await.unwrap();
    assert!(list.is_empty());
}

async fn the_session_line_may_carry_more_after_a_backslash(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    let first = format!("{}\\extra", granted.key.get());
    let mut client = ChannelClient::connect_with_lines(
        server.channel_addr(1),
        &first,
        granted.key,
        &["alice platform", "secret more"],
        Region::English,
    )
    .await
    .unwrap();
    assert!(client.character_list().await.unwrap().is_empty());
}

async fn an_unknown_key_closes(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    let other = SessionKey::new(granted.key.get() % SessionKey::MAX + 1).unwrap();
    let mut client = ChannelClient::connect(server.channel_addr(1), other, "alice", "secret", Region::English)
        .await
        .unwrap();
    assert!(client.closed_within(CLOSE_WAIT).await);
    // Not a number at all.
    let mut client = ChannelClient::connect_with_lines(
        server.channel_addr(1),
        "hello",
        granted.key,
        &["alice", "secret"],
        Region::English,
    )
    .await
    .unwrap();
    assert!(client.closed_within(CLOSE_WAIT).await);
}

async fn the_account_line_must_name_the_sessions_account(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    server.account("bob", "secret").await;
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    let mut client = ChannelClient::connect(server.channel_addr(1), granted.key, "bob", "secret", Region::English)
        .await
        .unwrap();
    assert!(client.closed_within(CLOSE_WAIT).await);
    // The session still waits for the right account.
    let (_client, list) = server.enter_with(&granted, "alice", "secret", 1).await.unwrap();
    assert!(list.is_empty());
}

async fn a_wrong_password_closes(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    let mut client = ChannelClient::connect(server.channel_addr(1), granted.key, "alice", "nope", Region::English)
        .await
        .unwrap();
    assert!(client.closed_within(CLOSE_WAIT).await);
}

async fn a_key_works_once(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    let (_first, _) = server.enter_with(&granted, "alice", "secret", 1).await.unwrap();
    let second = server.enter_with(&granted, "alice", "secret", 2).await;
    assert!(matches!(second, Err(ClientError::Closed)), "{second:?}");
}

async fn an_expired_key_closes(repos: Repositories) {
    let server = server_with(repos, |c| c.session_key_lifetime = Duration::from_millis(100)).await;
    server.account("alice", "secret").await;
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let entered = server.enter_with(&granted, "alice", "secret", 1).await;
    assert!(matches!(entered, Err(ClientError::Closed)), "{entered:?}");
}

async fn a_full_channel_takes_only_moderators(repos: Repositories) {
    let server = server_with(repos, |c| c.channels[0].capacity = 1).await;
    server.account("alice", "secret").await;
    server.account("bob", "secret").await;
    server
        .account_with("mod", "secret", Role::Moderator, AccountStatus::Active)
        .await;
    let (_alice, _) = server.enter("alice", "secret").await.unwrap();
    let bob = server.login("bob", "secret").await.unwrap().granted().unwrap();
    let full = server.enter_with(&bob, "bob", "secret", 1).await;
    assert!(matches!(full, Err(ClientError::Closed)), "{full:?}");
    // The session still waits: another channel takes it.
    let (_bob, _) = server.enter_with(&bob, "bob", "secret", 2).await.unwrap();
    let (_moderator, _) = server.enter("mod", "secret").await.unwrap();
}

async fn maintenance_and_bans_are_checked_again(repos: Repositories) {
    let server = server(repos.clone()).await;
    let alice = server.account("alice", "secret").await;
    server.account("bob", "secret").await;
    let granted = server.login("bob", "secret").await.unwrap().granted().unwrap();
    server.lobby.set_maintenance(true);
    let refused = server.enter_with(&granted, "bob", "secret", 1).await;
    assert!(matches!(refused, Err(ClientError::Closed)), "{refused:?}");
    server.lobby.set_maintenance(false);

    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    repos
        .accounts
        .add_ban(NewBan {
            account: alice,
            reason: "test".into(),
            issued_by: "tests".into(),
            starts_at: Timestamp::now(),
            ends_at: None,
        })
        .await
        .unwrap();
    let refused = server.enter_with(&granted, "alice", "secret", 1).await;
    assert!(matches!(refused, Err(ClientError::Closed)), "{refused:?}");
}

async fn a_silent_handshake_is_closed(repos: Repositories) {
    let server = server_with(repos, |c| c.timeouts.handshake = Duration::from_millis(200)).await;
    server.account("alice", "secret").await;
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    // The key line only: the account and password never come.
    let first = granted.key.get().to_string();
    let mut client =
        ChannelClient::connect_with_lines(server.channel_addr(1), &first, granted.key, &[], Region::English)
            .await
            .unwrap();
    assert!(client.closed_within(CLOSE_WAIT).await);
}

async fn keepalives_hold_an_idle_connection_open(repos: Repositories) {
    // Keep-alives at a tenth of the idle timeout, for longer than it: only they hold the connection open.
    let idle = Duration::from_secs(3);
    let server = server_with(repos, |c| c.timeouts.idle = idle).await;
    server.account("alice", "secret").await;
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    for _ in 0..12 {
        tokio::time::sleep(idle / 10).await;
        client.send("0").await.unwrap();
    }
    assert!(!client.closed_within(idle / 10).await);
    assert!(client.closed_within(CLOSE_WAIT).await);
}

async fn too_many_password_attempts_close(repos: Repositories) {
    let server = server_with(repos, |c| {
        // Two logins, then one handshake password.
        c.limits.login_attempts = RateLimit {
            burst: 3,
            refill: Duration::from_secs(3600),
        };
    })
    .await;
    server.account("alice", "secret").await;
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    let mut wrong = ChannelClient::connect(server.channel_addr(1), granted.key, "alice", "nope", Region::English)
        .await
        .unwrap();
    assert!(wrong.closed_within(CLOSE_WAIT).await);
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    let refused = server.enter_with(&granted, "alice", "secret", 1).await;
    assert!(matches!(refused, Err(ClientError::Closed)), "{refused:?}");
}

async fn the_load_counts_the_sessions_on_the_channel(repos: Repositories) {
    let server = server_with(repos, |c| c.channels[0].capacity = 4).await;
    server.account("alice", "secret").await;
    server.account("bob", "secret").await;
    let (_alice, _) = server.enter("alice", "secret").await.unwrap();
    let granted = server.login("bob", "secret").await.unwrap().granted().unwrap();
    // One session of four: 1 × 20 / 4.
    assert_eq!(granted.channels[0].load, 5);
    assert_eq!(granted.channels[1].load, 0);
}

async fn an_account_and_password_like_a_keepalive_enter(repos: Repositories) {
    // The account and password lines are taken as they come, as in the reference server: `0` there is no keep-alive.
    let server = server(repos).await;
    server.account("0", "0").await;
    let (_client, list) = server.enter("0", "0").await.unwrap();
    assert!(list.is_empty());
}
