//! The hand-over v2 over TCP (`docs/spec/connection/sessions.md` §1, §3.1, §5): packet lines through the inbound
//! queue, the flood limit, the *leaving* state and the bounded wait of a new login, and the channel move with its
//! cross-channel handshake (`DAC`).

use crate::support::{CLOSE_WAIT, both_backends, server, server_with};
use ids::ChannelId;
use lobby::{ChannelMoveError, LinkId, SessionState, WorldEntry};
use packets::login::LoginRefusal;
use persistence::Repositories;
use std::time::Duration;
use testkit::client::{ChannelClient, ClientError, Granted, LoginAnswer};
use testkit::harness::{TestServer, WorldEvent};
use tokio::time::Instant;

both_backends!(
    the_world_takes_the_packet_lines_in_order,
    a_client_that_floods_its_queue_is_disconnected,
    a_world_that_closes_the_queue_ends_the_connection,
    the_last_lines_before_a_disconnect_reach_the_world,
    a_login_waits_for_the_final_save,
    the_wait_for_the_final_save_is_bounded,
    a_channel_move_takes_the_session_to_the_target_channel_once,
    a_reconnect_before_the_old_connection_ended_waits_for_the_move,
    a_cross_channel_line_needs_a_granted_move,
    a_cross_channel_line_selects_only_the_character_that_moved,
    a_world_that_closes_the_queue_ends_a_connection_sending_only_keep_alives,
    a_leaving_session_lapses_at_its_bound_without_a_login,
    an_abandoned_reconnect_does_not_take_the_move,
    an_abandoned_reconnect_that_filled_its_buffer_does_not_take_the_move,
);

const ONE: ChannelId = ChannelId::new(1);
const TWO: ChannelId = ChannelId::new(2);

/// Signs in `name` (password `secret`), enters channel 1, creates a character in slot 0 when the account has none, and
/// enters the world with it. Returns the client, the server list, the entry and its link.
async fn in_world(server: &TestServer, name: &str) -> (ChannelClient, Granted, Box<WorldEntry>, LinkId) {
    let granted = server.login(name, "secret").await.unwrap().granted().unwrap();
    let (mut client, list) = server.enter_with(&granted, name, "secret", 1).await.unwrap();
    if list.is_empty() {
        client.send(&format!("Char_NEW {name}Hero 0 0 0 0")).await.unwrap();
        client.character_list().await.unwrap();
    }
    client.send("select 0").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), "OK");
    let before = server.world.events().len();
    client.send("game_start").await.unwrap();
    let events = server.world.wait_for(before + 1, CLOSE_WAIT).await;
    let Some(WorldEvent::Entered(entry, link)) = events.get(before) else {
        panic!("{events:?}");
    };
    (client, granted, entry.clone(), *link)
}

/// Waits until `check` holds, at most [`CLOSE_WAIT`].
async fn eventually(mut check: impl FnMut() -> bool) -> bool {
    let deadline = Instant::now() + CLOSE_WAIT;
    while !check() {
        if Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    true
}

async fn the_world_takes_the_packet_lines_in_order(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let (mut client, _, _, link) = in_world(&server, "alice").await;
    for line in ["walk 10 12 1 11", "0", "say héllo", "preq", "0", "$teleport 1 2 3"] {
        client.send(line).await.unwrap();
    }
    // Keep-alives stay in the lobby; everything else reaches the world as sent.
    assert_eq!(
        server.world.wait_for_lines(link, 4, CLOSE_WAIT).await,
        ["walk 10 12 1 11", "say héllo", "preq", "$teleport 1 2 3"]
    );
    assert!(!client.closed_within(Duration::from_millis(50)).await);
}

async fn a_client_that_floods_its_queue_is_disconnected(repos: Repositories) {
    // Room for three lines of 10 bytes; the recording world reads nothing until asked.
    let limit = 3 * (10 + lobby::LINE_COST);
    let server = server_with(repos, |config| config.limits.inbound = limit).await;
    let id = server.account("alice", "secret").await;
    let (mut client, _, _, link) = in_world(&server, "alice").await;
    for _ in 0..3 {
        client.send("walk 1 2 3").await.unwrap();
    }
    // Keep-alives do not count.
    client.send("0").await.unwrap();
    assert!(!client.closed_within(Duration::from_millis(50)).await);
    // Waited for, not read at once: under load the connection may queue the lines after the 50 ms above.
    assert_eq!(
        server.world.wait_for_lines(link, 3, CLOSE_WAIT).await.len(),
        3,
        "read: room again"
    );
    for _ in 0..3 {
        client.send("walk 1 2 3").await.unwrap();
    }
    client.send("walk 1 2 4").await.unwrap();
    assert!(client.closed_within(CLOSE_WAIT).await);
    // The world hears the exit, and the session ends.
    let events = server.world.wait_for(2, CLOSE_WAIT).await;
    assert!(
        matches!(events.as_slice(), [WorldEvent::Entered(..), WorldEvent::Left(_)]),
        "{events:?}"
    );
    let sessions = std::sync::Arc::clone(server.lobby.sessions());
    assert!(eventually(|| sessions.get(id).is_none()).await);
}

async fn a_world_that_closes_the_queue_ends_the_connection(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let (mut client, _, _, link) = in_world(&server, "alice").await;
    server.world.close_link(link);
    client.send("walk 1 2 3").await.unwrap();
    assert!(client.closed_within(CLOSE_WAIT).await);
    let events = server.world.wait_for(2, CLOSE_WAIT).await;
    assert!(
        matches!(events.as_slice(), [WorldEvent::Entered(..), WorldEvent::Left(_)]),
        "{events:?}"
    );
}

/// Council round 1 of Phase 2: the connection's end dropped the lines already queued, so a final `walk` before a
/// disconnect was lost (and the exit could save the cell before it). The queue is sealed before the world hears the
/// exit, and its last lines are still read.
async fn the_last_lines_before_a_disconnect_reach_the_world(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let (mut client, _, _, link) = in_world(&server, "alice").await;
    client.send("walk 10 12 1 11").await.unwrap();
    client.send("walk 11 12 1 11").await.unwrap();
    client.close().await;
    let events = server.world.wait_for(2, CLOSE_WAIT).await;
    assert!(matches!(events.last(), Some(WorldEvent::Left(_))), "{events:?}");
    assert_eq!(server.world.sealed_at_exit(link), Some(true));
    assert_eq!(server.world.lines(link), ["walk 10 12 1 11", "walk 11 12 1 11"]);
}

async fn a_login_waits_for_the_final_save(repos: Repositories) {
    let server = server(repos).await;
    let id = server.account("alice", "secret").await;
    server.world.set_holding_exits(true);
    let (client, _, entry, _) = in_world(&server, "alice").await;
    client.close().await;
    server.world.wait_for(2, CLOSE_WAIT).await;
    let sessions = std::sync::Arc::clone(server.lobby.sessions());
    assert!(matches!(
        sessions.get(id).map(|s| s.state),
        Some(SessionState::Leaving { character, moving_to: None, .. }) if character == entry.character.id
    ));
    assert_eq!(sessions.on_channel(ONE), 0);

    // The login waits while the world saves, and is answered once the save is done.
    let login = server.login("alice", "secret");
    let complete = async {
        tokio::time::sleep(Duration::from_millis(200)).await;
        assert_eq!(server.world.complete_exits(), 1);
        Instant::now()
    };
    let answered = async { (login.await.unwrap(), Instant::now()) };
    let ((answer, answered), completed) = crate::support::both(answered, complete).await;
    assert!(matches!(answer, LoginAnswer::Granted(_)), "{answer:?}");
    assert!(answered >= completed, "answered before the save was done");
}

async fn the_wait_for_the_final_save_is_bounded(repos: Repositories) {
    let leave = Duration::from_millis(300);
    let server = server_with(repos, |config| config.timeouts.leave = leave).await;
    server.account("alice", "secret").await;
    server.world.set_holding_exits(true);
    let (client, _, _, _) = in_world(&server, "alice").await;
    client.close().await;
    server.world.wait_for(2, CLOSE_WAIT).await;
    // The world never completes: the login is answered once the wait lapses, well before its own deadline.
    let started = Instant::now();
    let answer = server.login("alice", "secret").await.unwrap();
    assert!(matches!(answer, LoginAnswer::Granted(_)), "{answer:?}");
    assert!(started.elapsed() < Duration::from_secs(4));
    // A completion that comes later changes nothing.
    assert_eq!(server.world.complete_exits(), 1);
}

/// Grants `entry` a move to channel 2 and ends its connection, as the world does after the save (`mz`, `it`, then
/// closing the output).
async fn move_to_two(server: &TestServer, client: &mut ChannelClient, entry: &WorldEntry) {
    let left = server.world.events().len() + 1;
    entry.session.grant_channel_move(TWO).unwrap();
    entry.outbox.push_channel_packet(b"mz 127.0.0.1 4012 0").unwrap();
    entry.outbox.close();
    assert_eq!(client.recv().await.unwrap(), "mz 127.0.0.1 4012 0");
    assert!(client.closed_within(CLOSE_WAIT).await);
    let events = server.world.wait_for(left, CLOSE_WAIT).await;
    assert!(matches!(events.last(), Some(WorldEvent::Left(_))), "{events:?}");
}

/// Connects to `channel` with the cross-channel handshake: the session key, then `line`.
async fn cross_channel(server: &TestServer, granted: &Granted, channel: u8, line: &str) -> ChannelClient {
    let key = granted.key;
    ChannelClient::connect_with_lines(
        server.channel_addr(channel),
        &key.get().to_string(),
        key,
        &[line],
        granted.region,
    )
    .await
    .unwrap()
}

async fn a_channel_move_takes_the_session_to_the_target_channel_once(repos: Repositories) {
    let server = server(repos).await;
    let id = server.account("alice", "secret").await;
    let (mut client, granted, entry, _) = in_world(&server, "alice").await;
    assert_eq!(
        entry.session.grant_channel_move(ONE),
        Err(ChannelMoveError::SameChannel)
    );
    move_to_two(&server, &mut client, &entry).await;
    let sessions = std::sync::Arc::clone(server.lobby.sessions());
    assert!(matches!(
        sessions.get(id).map(|s| s.state),
        Some(SessionState::Moving { to: TWO, .. })
    ));
    // Meanwhile the account cannot sign in again.
    assert_eq!(
        server.login("alice", "secret").await.unwrap(),
        LoginAnswer::Refused(LoginRefusal::AlreadyConnected)
    );

    // Channel 2 takes the key with `DAC` (as the client sends it: account, slot, region), selects the character at
    // once, and `game_start` enters the world there.
    let mut moved = cross_channel(&server, &granted, 2, "DAC alice 0 7").await;
    assert_eq!(moved.recv().await.unwrap(), "OK");
    // `OK` only, as the reference server's character pre-load: a character list here would send the client back to
    // the character screen (`clist_end`).
    assert!(matches!(
        moved.recv_within(Duration::from_millis(200)).await,
        Err(ClientError::TimedOut)
    ));
    moved.send("game_start").await.unwrap();
    let events = server.world.wait_for(3, CLOSE_WAIT).await;
    let Some(WorldEvent::Entered(again, _)) = events.get(2) else {
        panic!("{events:?}");
    };
    assert_eq!((again.channel, again.character.id), (TWO, entry.character.id));
    assert_eq!(sessions.on_channel(TWO), 1);
    assert_eq!(sessions.on_channel(ONE), 0);

    // Once: the key does not take the session again, with `DAC` or the password.
    let mut late = cross_channel(&server, &granted, 2, "DAC alice 0").await;
    assert!(late.closed_within(CLOSE_WAIT).await);
    let late = server.enter_with(&granted, "alice", "secret", 2).await;
    assert!(late.is_err(), "the key opened a second session");
    assert_eq!(sessions.on_channel(TWO), 1);
}

async fn a_reconnect_before_the_old_connection_ended_waits_for_the_move(repos: Repositories) {
    let server = server(repos).await;
    let id = server.account("alice", "secret").await;
    server.world.set_holding_exits(true);
    let (mut client, granted, entry, _) = in_world(&server, "alice").await;
    // The move is granted, but the old connection is still open: the client reconnects at once (it read `mz` before
    // the old connection's task told the registry).
    entry.session.grant_channel_move(TWO).unwrap();
    let mut moved = cross_channel(&server, &granted, 2, "DAC alice 0").await;
    assert!(
        !moved.closed_within(Duration::from_millis(100)).await,
        "refused as an unknown key"
    );
    // The old connection ends and the world completes the exit: the target channel takes the move.
    entry.outbox.push_channel_packet(b"mz 127.0.0.1 4012 0").unwrap();
    entry.outbox.close();
    assert_eq!(client.recv().await.unwrap(), "mz 127.0.0.1 4012 0");
    assert!(client.closed_within(CLOSE_WAIT).await);
    server.world.wait_for(2, CLOSE_WAIT).await;
    assert_eq!(server.world.complete_exits(), 1);
    assert_eq!(moved.recv().await.unwrap(), "OK");
    let sessions = std::sync::Arc::clone(server.lobby.sessions());
    assert!(matches!(
        sessions.get(id).map(|s| s.state),
        Some(SessionState::ChoosingCharacter { channel: TWO })
    ));
}

async fn a_cross_channel_line_needs_a_granted_move(repos: Repositories) {
    let server = server(repos).await;
    let id = server.account("alice", "secret").await;
    // A session fresh from the login: `DAC` is refused with `failc 6` and the connection closes; the session still
    // waits for a normal handshake.
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    let mut client = cross_channel(&server, &granted, 2, "DAC alice 0").await;
    assert_eq!(client.recv().await.unwrap(), "failc 6");
    assert!(client.closed_within(CLOSE_WAIT).await);
    let (client, _) = server.enter_with(&granted, "alice", "secret", 1).await.unwrap();
    client.close().await;
    let sessions = std::sync::Arc::clone(server.lobby.sessions());
    assert!(eventually(|| sessions.get(id).is_none()).await);

    // A granted move: another account's name answers `failc 6`, the wrong channel closes; the move still waits.
    let (mut client, granted, entry, _) = in_world(&server, "alice").await;
    move_to_two(&server, &mut client, &entry).await;
    let mut wrong_name = cross_channel(&server, &granted, 2, "DAC bob 0").await;
    assert_eq!(wrong_name.recv().await.unwrap(), "failc 6");
    assert!(wrong_name.closed_within(CLOSE_WAIT).await);
    let mut wrong_channel = cross_channel(&server, &granted, 1, "DAC alice 0").await;
    assert!(matches!(wrong_channel.recv().await, Err(ClientError::Closed)));
    // `^` reads as a space, as in the reference server.
    let mut right = cross_channel(&server, &granted, 2, "DAC^alice^0").await;
    assert_eq!(right.recv().await.unwrap(), "OK");
}

async fn a_cross_channel_line_selects_only_the_character_that_moved(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let (mut client, granted, entry, _) = in_world(&server, "alice").await;
    move_to_two(&server, &mut client, &entry).await;
    // A slot that is no number closes before anything is checked: the move still waits.
    let mut no_slot = cross_channel(&server, &granted, 2, "DAC alice x").await;
    assert!(matches!(no_slot.recv().await, Err(ClientError::Closed)));
    let sessions = std::sync::Arc::clone(server.lobby.sessions());
    assert!(matches!(
        sessions.get(entry.account).map(|s| s.state),
        Some(SessionState::Moving { .. })
    ));
    // Slot 1 is empty: closed without an answer, and the move is taken with it (the session ended with that
    // connection, as after any claim).
    let mut empty = cross_channel(&server, &granted, 2, "DAC alice 1").await;
    assert!(matches!(empty.recv().await, Err(ClientError::Closed)));
    let mut after = cross_channel(&server, &granted, 2, "DAC alice 0").await;
    assert!(matches!(after.recv().await, Err(ClientError::Closed)));
    assert!(eventually(|| sessions.get(entry.account).is_none()).await);
}

/// Council round 2 of Phase 2: keep-alives were skipped before the link was looked at, so a client sending only
/// keep-alives after the world closed its queue stayed in the world with no world behind it, and every login of the
/// account got `failc 4`. A closed queue ends the connection at its next packet, keep-alive or not.
async fn a_world_that_closes_the_queue_ends_a_connection_sending_only_keep_alives(repos: Repositories) {
    let server = server(repos).await;
    let id = server.account("alice", "secret").await;
    let (mut client, _, _, link) = in_world(&server, "alice").await;
    server.world.close_link(link);
    client.send("0").await.unwrap();
    assert!(client.closed_within(CLOSE_WAIT).await);
    let events = server.world.wait_for(2, CLOSE_WAIT).await;
    assert!(
        matches!(events.as_slice(), [WorldEvent::Entered(..), WorldEvent::Left(_)]),
        "{events:?}"
    );
    let sessions = std::sync::Arc::clone(server.lobby.sessions());
    assert!(eventually(|| sessions.get(id).is_none()).await);
}

/// Council round 2 of Phase 2: a leave bound that lapsed was only noticed (and logged) by a later completion or login;
/// with neither, the session stayed in the registry. It is forgotten at its bound.
async fn a_leaving_session_lapses_at_its_bound_without_a_login(repos: Repositories) {
    let leave = Duration::from_millis(300);
    let server = server_with(repos, |config| config.timeouts.leave = leave).await;
    let id = server.account("alice", "secret").await;
    server.world.set_holding_exits(true);
    let (client, _, _, _) = in_world(&server, "alice").await;
    client.close().await;
    server.world.wait_for(2, CLOSE_WAIT).await;
    let sessions = std::sync::Arc::clone(server.lobby.sessions());
    assert!(matches!(
        sessions.get(id).map(|s| s.state),
        Some(SessionState::Leaving { .. })
    ));
    let started = Instant::now();
    assert!(eventually(|| sessions.get(id).is_none()).await);
    assert!(started.elapsed() < Duration::from_secs(4), "{:?}", started.elapsed());
    // A completion that comes later changes nothing.
    assert_eq!(server.world.complete_exits(), 1);
    assert!(sessions.get(id).is_none());
}

/// Council round 2 of Phase 2: the target channel of a move waited for the world's final save and ran its queries
/// without reading the connection, so a first reconnect the client abandoned during the save still took the move once
/// the save was done, and the client's next reconnect was refused. A connection that ends while it waits takes nothing.
async fn an_abandoned_reconnect_does_not_take_the_move(repos: Repositories) {
    let server = server(repos).await;
    let id = server.account("alice", "secret").await;
    server.world.set_holding_exits(true);
    let (mut client, granted, entry, _) = in_world(&server, "alice").await;
    move_to_two(&server, &mut client, &entry).await;
    // The save is held: the first reconnect waits for it, then the client leaves.
    let first = cross_channel(&server, &granted, 2, "DAC alice 0").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    first.close().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let mut second = cross_channel(&server, &granted, 2, "DAC alice 0").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(server.world.complete_exits(), 1);
    assert_eq!(second.recv().await.unwrap(), "OK");
    let sessions = std::sync::Arc::clone(server.lobby.sessions());
    assert!(matches!(
        sessions.get(id).map(|s| s.state),
        Some(SessionState::ChoosingCharacter { channel: TWO })
    ));
    assert!(!second.closed_within(Duration::from_millis(100)).await);
}

/// Council round 3 of Phase 2: the wait of the target channel stopped reading the connection once its receive buffer was
/// full, so a reconnect that filled it during the save and then left was not noticed, and still took the move once the
/// save was done. Before `OK` the client has no business sending that much: a full buffer ends the handshake there.
async fn an_abandoned_reconnect_that_filled_its_buffer_does_not_take_the_move(repos: Repositories) {
    let server = server(repos).await;
    let id = server.account("alice", "secret").await;
    server.world.set_holding_exits(true);
    let (mut client, granted, entry, _) = in_world(&server, "alice").await;
    move_to_two(&server, &mut client, &entry).await;
    // The save is held: the first reconnect waits for it, sends more than the frame limit, then leaves.
    let mut first = cross_channel(&server, &granted, 2, "DAC alice 0").await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    let line = "walk 10 12 1 11";
    for _ in 0..2 * proto::channel::DEFAULT_LIMIT / line.len() {
        // The server may close first; the client leaves all the same.
        if first.send(line).await.is_err() {
            break;
        }
    }
    first.close().await;
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!(server.world.complete_exits(), 1);
    tokio::time::sleep(Duration::from_millis(200)).await;
    // The abandoned connection took nothing: the move still waits, and the next reconnect takes it.
    let sessions = std::sync::Arc::clone(server.lobby.sessions());
    assert!(
        matches!(
            sessions.get(id).map(|s| s.state),
            Some(SessionState::Moving { to: TWO, .. })
        ),
        "{:?}",
        sessions.get(id)
    );
    let mut second = cross_channel(&server, &granted, 2, "DAC alice 0").await;
    assert_eq!(second.recv().await.unwrap(), "OK");
    assert!(matches!(
        sessions.get(id).map(|s| s.state),
        Some(SessionState::ChoosingCharacter { channel: TWO })
    ));
    assert!(!second.closed_within(Duration::from_millis(100)).await);
}
