//! Selecting a character and the hand-over to the world (`docs/spec/characters/selection.md`, "Selection").

use crate::support::{CLOSE_WAIT, assert_no_answer, both_backends, server};
use ids::ChannelId;
use lobby::SessionState;
use packets::login::LoginRefusal;
use persistence::Repositories;
use std::time::Duration;
use testkit::client::LoginAnswer;
use testkit::harness::WorldEvent;

both_backends!(
    game_start_hands_the_character_to_the_world,
    the_end_of_the_connection_tells_the_world,
    an_empty_slot_closes,
    a_second_selection_closes,
    a_refusing_world_closes_and_ends_the_session,
    the_screen_is_closed_on_shutdown,
);

async fn game_start_hands_the_character_to_the_world(repos: Repositories) {
    let server = server(repos).await;
    let id = server.account("alice", "secret").await;
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    client.send("Char_NEW Hero 1 0 0 0").await.unwrap();
    client.character_list().await.unwrap();
    client.send("select 1").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), "OK");
    // Packets other than `game_start` are not for the screen any more.
    client.send("Char_NEW Other 2 0 0 0").await.unwrap();
    client.send("game_start").await.unwrap();
    let events = server.world.wait_for(1, CLOSE_WAIT).await;
    let [WorldEvent::Entered(entry, link)] = events.as_slice() else {
        panic!("{events:?}");
    };
    assert_eq!(entry.account, id);
    assert_eq!(entry.character.name.as_str(), "Hero");
    assert_eq!(entry.channel, ChannelId::new(1));
    let session = server.lobby.sessions().get(id).unwrap();
    assert_eq!(
        session.state,
        SessionState::InWorld {
            channel: ChannelId::new(1),
            character: entry.character.id,
            moving_to: None,
        }
    );
    // The world sends through the client's queue, in wire bytes.
    entry.outbox.push_channel_packet(b"info from the world").unwrap();
    assert_eq!(client.recv().await.unwrap(), "info from the world");
    // Later packets go to the world, keep-alives aside; nothing comes back.
    client.send("walk 10 10 1 11").await.unwrap();
    client.send("0").await.unwrap();
    client.send("say hello").await.unwrap();
    assert_eq!(
        server.world.wait_for_lines(*link, 2, CLOSE_WAIT).await,
        ["walk 10 10 1 11", "say hello"]
    );
    assert!(!client.closed_within(Duration::from_millis(100)).await);
}

async fn the_end_of_the_connection_tells_the_world(repos: Repositories) {
    let server = server(repos).await;
    let id = server.account("alice", "secret").await;
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    client.send("Char_NEW Hero 0 0 0 0").await.unwrap();
    client.character_list().await.unwrap();
    client.send("select 0").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), "OK");
    client.send("game_start").await.unwrap();
    server.world.wait_for(1, CLOSE_WAIT).await;
    client.close().await;
    let events = server.world.wait_for(2, CLOSE_WAIT).await;
    let [WorldEvent::Entered(entry, link), WorldEvent::Left(exit)] = events.as_slice() else {
        panic!("{events:?}");
    };
    assert_eq!(exit.account, id);
    assert_eq!(exit.character, entry.character.id);
    assert_eq!(exit.link, *link);
    // The session ended with the connection.
    let deadline = tokio::time::Instant::now() + CLOSE_WAIT;
    while server.lobby.sessions().get(id).is_some() {
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert!(matches!(
        server.login("alice", "secret").await.unwrap(),
        LoginAnswer::Granted(_)
    ));
}

async fn an_empty_slot_closes(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    client.send("select 0").await.unwrap();
    assert!(client.closed_within(CLOSE_WAIT).await);
}

async fn a_second_selection_closes(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    client.send("Char_NEW Hero 0 0 0 0").await.unwrap();
    client.character_list().await.unwrap();
    // A selection that does not decode is ignored.
    client.send("select x").await.unwrap();
    assert_no_answer(&mut client).await;
    client.send("select 0").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), "OK");
    client.send("select 0").await.unwrap();
    assert!(client.closed_within(CLOSE_WAIT).await);
    assert!(server.world.events().is_empty());
}

async fn a_refusing_world_closes_and_ends_the_session(repos: Repositories) {
    let server = server(repos).await;
    let id = server.account("alice", "secret").await;
    server.world.set_refusing(true);
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    client.send("Char_NEW Hero 0 0 0 0").await.unwrap();
    client.character_list().await.unwrap();
    client.send("select 0").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), "OK");
    client.send("game_start").await.unwrap();
    assert!(client.closed_within(CLOSE_WAIT).await);
    // Nothing entered, so nothing leaves.
    assert!(server.world.events().is_empty());
    let deadline = tokio::time::Instant::now() + CLOSE_WAIT;
    while server.lobby.sessions().get(id).is_some() {
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    assert_ne!(
        server.login("alice", "secret").await.unwrap(),
        LoginAnswer::Refused(LoginRefusal::AlreadyConnected)
    );
}

async fn the_screen_is_closed_on_shutdown(repos: Repositories) {
    let server = server(repos).await;
    server.account("alice", "secret").await;
    server.account("bob", "secret").await;
    let (mut alice, _) = server.enter("alice", "secret").await.unwrap();
    let (mut bob, _) = server.enter("bob", "secret").await.unwrap();
    bob.send("Char_NEW Hero 0 0 0 0").await.unwrap();
    bob.character_list().await.unwrap();
    bob.send("select 0").await.unwrap();
    assert_eq!(bob.recv().await.unwrap(), "OK");
    bob.send("game_start").await.unwrap();
    server.world.wait_for(1, CLOSE_WAIT).await;
    let world = std::sync::Arc::clone(&server.world);
    assert_eq!(server.stop().await, lobby::Stopped::Drained);
    assert!(alice.closed_within(CLOSE_WAIT).await);
    assert!(bob.closed_within(CLOSE_WAIT).await);
    assert!(matches!(
        world.events().as_slice(),
        [WorldEvent::Entered(..), WorldEvent::Left(_)]
    ));
}
