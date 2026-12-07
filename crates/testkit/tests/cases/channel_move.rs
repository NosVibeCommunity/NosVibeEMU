//! A channel move over TCP with the game's systems and the real world's runtime (`docs/spec/world/channels.md`):
//! `channel.move` saves the player, the host waits for that save, grants the cross-channel ticket, sends `mz` and
//! `it` and ends the connection; the client enters the target channel with `DAC` where the save put it. A save that
//! is not written, or a target the world cannot send the client to, cancels the move and the player stays. A save
//! replaced by a newer one before it was written lets the move wait for the newer one.

use crate::support::{CLOSE_WAIT, both_backends};
use content::CellPos;
use ids::{AccountId, ChannelId, CharacterId, CharacterSlot, MapId};
use lobby::LobbyConfig;
use persistence::{
    Character, CharacterRepository, CharacterSnapshot, CreateCharacterError, NewCharacter, ReplaceAccount,
    ReplaceCharactersError, Replaced, RepoError, RepoFuture, Repositories, SaveCharacterError, Timestamp,
};
use runtime::PlayerView;
use shard::CommandCaller;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::Duration;
use testkit::client::{ChannelClient, ClientError, Granted};
use testkit::harness::{WorldServer, test_config};
use tokio::sync::Semaphore;
use tokio::time::Instant;

both_backends!(
    a_channel_move_saves_then_sends_the_client_to_the_target_channel,
    a_move_to_a_channel_the_world_cannot_send_the_client_to_is_refused,
    a_save_that_is_not_written_cancels_the_move,
    a_move_whose_save_is_replaced_waits_for_the_newer_one,
    a_move_whose_save_is_replaced_by_one_that_fails_is_cancelled,
);

const ONE: ChannelId = ChannelId::new(1);
const TWO: ChannelId = ChannelId::new(2);
const TOWN: MapId = MapId::new(1);

/// A repository whose saves are refused (as a snapshot that does not fit its columns: no retry) while `refusing`.
struct RefusedSaves {
    inner: Arc<dyn CharacterRepository>,
    refusing: AtomicBool,
}

impl CharacterRepository for RefusedSaves {
    fn list_characters(&self, account: AccountId) -> RepoFuture<'_, Vec<Character>> {
        self.inner.list_characters(account)
    }

    fn character_in_slot(&self, account: AccountId, slot: CharacterSlot) -> RepoFuture<'_, Option<Character>> {
        self.inner.character_in_slot(account, slot)
    }

    fn create_character(&self, character: NewCharacter) -> RepoFuture<'_, Character, CreateCharacterError> {
        self.inner.create_character(character)
    }

    fn delete_character(
        &self,
        account: AccountId,
        slot: CharacterSlot,
        now: Timestamp,
    ) -> RepoFuture<'_, Option<CharacterId>> {
        self.inner.delete_character(account, slot, now)
    }

    fn save_character(&self, snapshot: CharacterSnapshot, version: u64) -> RepoFuture<'_, (), SaveCharacterError> {
        if self.refusing.load(Ordering::Acquire) {
            return Box::pin(async { Err(SaveCharacterError::Repo(RepoError::Unstorable { column: "test" })) });
        }
        self.inner.save_character(snapshot, version)
    }

    fn save_characters(&self, parts: [(CharacterSnapshot, u64); 2]) -> RepoFuture<'_, (), persistence::SaveJointError> {
        self.inner.save_characters(parts)
    }

    fn save_character_with(
        &self,
        snapshot: CharacterSnapshot,
        version: u64,
        write: persistence::RealmWrite,
    ) -> RepoFuture<'_, (), SaveCharacterError> {
        self.inner.save_character_with(snapshot, version, write)
    }

    fn replace_characters(
        &self,
        account: ReplaceAccount,
        characters: Vec<NewCharacter>,
        save_version: u64,
        now: Timestamp,
    ) -> RepoFuture<'_, Replaced, ReplaceCharactersError> {
        self.inner.replace_characters(account, characters, save_version, now)
    }

    fn count_on_maps<'a>(&'a self, maps: &'a [MapId]) -> RepoFuture<'a, Vec<(MapId, u64)>> {
        self.inner.count_on_maps(maps)
    }
}

/// A repository whose saves wait for a permit of `gate` while `holding`, then are refused while `refusing` (as
/// [`RefusedSaves`]); `entered` counts the saves that reached it.
struct GatedSaves {
    inner: Arc<dyn CharacterRepository>,
    holding: AtomicBool,
    refusing: AtomicBool,
    gate: Semaphore,
    entered: AtomicUsize,
}

impl CharacterRepository for GatedSaves {
    fn list_characters(&self, account: AccountId) -> RepoFuture<'_, Vec<Character>> {
        self.inner.list_characters(account)
    }

    fn character_in_slot(&self, account: AccountId, slot: CharacterSlot) -> RepoFuture<'_, Option<Character>> {
        self.inner.character_in_slot(account, slot)
    }

    fn create_character(&self, character: NewCharacter) -> RepoFuture<'_, Character, CreateCharacterError> {
        self.inner.create_character(character)
    }

    fn delete_character(
        &self,
        account: AccountId,
        slot: CharacterSlot,
        now: Timestamp,
    ) -> RepoFuture<'_, Option<CharacterId>> {
        self.inner.delete_character(account, slot, now)
    }

    fn save_character(&self, snapshot: CharacterSnapshot, version: u64) -> RepoFuture<'_, (), SaveCharacterError> {
        Box::pin(async move {
            self.entered.fetch_add(1, Ordering::AcqRel);
            if self.holding.load(Ordering::Acquire) {
                self.gate.acquire().await.expect("the gate stays open").forget();
            }
            if self.refusing.load(Ordering::Acquire) {
                return Err(SaveCharacterError::Repo(RepoError::Unstorable { column: "test" }));
            }
            self.inner.save_character(snapshot, version).await
        })
    }

    fn save_characters(&self, parts: [(CharacterSnapshot, u64); 2]) -> RepoFuture<'_, (), persistence::SaveJointError> {
        self.inner.save_characters(parts)
    }

    fn save_character_with(
        &self,
        snapshot: CharacterSnapshot,
        version: u64,
        write: persistence::RealmWrite,
    ) -> RepoFuture<'_, (), SaveCharacterError> {
        self.inner.save_character_with(snapshot, version, write)
    }

    fn replace_characters(
        &self,
        account: ReplaceAccount,
        characters: Vec<NewCharacter>,
        save_version: u64,
        now: Timestamp,
    ) -> RepoFuture<'_, Replaced, ReplaceCharactersError> {
        self.inner.replace_characters(account, characters, save_version, now)
    }

    fn count_on_maps<'a>(&'a self, maps: &'a [MapId]) -> RepoFuture<'a, Vec<(MapId, u64)>> {
        self.inner.count_on_maps(maps)
    }
}

fn lobby_config() -> LobbyConfig {
    let mut config = test_config();
    config.creation_cooldown = Duration::ZERO;
    config
}

async fn start(repos: Repositories) -> WorldServer {
    let config = lobby_config();
    let world = WorldServer::world_config(&config);
    let registry = Arc::new(testkit::replay::server_registry().expect("the server's systems register"));
    WorldServer::start(config, repos, registry, &world)
        .await
        .expect("binding loopback ports")
}

/// Signs `alice` in, creates `aliceHero` and enters channel 1 with it (on the start cell, (12, 6) of the town), and
/// reads its map join.
async fn alice_in_world(server: &WorldServer) -> (ChannelClient, Granted, AccountId) {
    let account = server.server.account("alice", "secret").await;
    let granted = server.server.login("alice", "secret").await.unwrap().granted().unwrap();
    let (mut client, _) = server.server.enter_with(&granted, "alice", "secret", 1).await.unwrap();
    client.send("Char_NEW aliceHero 0 0 0 0").await.unwrap();
    client.character_list().await.unwrap();
    client.enter_world(0).await.unwrap();
    client.wait_for("at", CLOSE_WAIT).await.unwrap();
    // The rest of the map join, until the connection is quiet.
    while client.recv_within(Duration::from_millis(100)).await.is_ok() {}
    (client, granted, account)
}

/// Runs a command on channel 1 as the operator.
async fn command(server: &WorldServer, name: &str, args: &str) -> String {
    server
        .runtime
        .command(ONE, name, args, CommandCaller::Operator)
        .await
        .unwrap()
        .unwrap()
}

/// The players of a channel's shard.
async fn players(server: &WorldServer, channel: ChannelId) -> Vec<PlayerView> {
    server.runtime.inspect(channel).await.unwrap().players
}

/// Waits until `check` holds for the players of `channel`, at most [`CLOSE_WAIT`].
async fn players_until(
    server: &WorldServer,
    channel: ChannelId,
    check: impl Fn(&[PlayerView]) -> bool,
) -> Vec<PlayerView> {
    let deadline = Instant::now() + CLOSE_WAIT;
    loop {
        let players = players(server, channel).await;
        if check(&players) {
            return players;
        }
        assert!(Instant::now() < deadline, "players of {channel}: {players:?}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Puts `aliceHero` on (13, 6) of the town with `player.teleport`: it is dirty, so the move saves it.
async fn step_aside(server: &WorldServer, client: &mut ChannelClient) {
    step_to(server, client, 13).await;
}

/// Puts `aliceHero` on (`x`, 6) of the town with `player.teleport`.
async fn step_to(server: &WorldServer, client: &mut ChannelClient, x: u16) {
    let answer = command(server, "player.teleport", &format!("x={x} y=6 player=aliceHero")).await;
    assert!(
        answer.contains(r#""map":1,"#) && answer.ends_with(&format!(r#""x":{x},"y":6}}"#)),
        "{answer}"
    );
    assert_eq!(
        client.wait_for("tp", CLOSE_WAIT).await.unwrap(),
        format!("tp 1 1 {x} 6 0")
    );
}

/// Starts a server on `repos` whose saves go through a [`GatedSaves`], with `aliceHero` in the world, then lets a
/// channel move wait for a save that a newer one replaces before it is written (council B R1): save 1 hangs in the
/// repository (a move to channel 9, which the host refuses, sends it), the move to channel 2 sends save 2, which
/// waits behind it, and save 3 (another refused move) replaces save 2, which the worker answers *superseded* at once.
/// The move must not go on then.
async fn a_move_behind_a_replaced_save(
    repos: Repositories,
) -> (WorldServer, ChannelClient, Arc<GatedSaves>, AccountId) {
    let gated = Arc::new(GatedSaves {
        inner: Arc::clone(&repos.characters),
        holding: AtomicBool::new(false),
        refusing: AtomicBool::new(false),
        gate: Semaphore::new(0),
        entered: AtomicUsize::new(0),
    });
    let repos = Repositories {
        accounts: Arc::clone(&repos.accounts),
        characters: Arc::clone(&gated) as Arc<dyn CharacterRepository>,
        items: Arc::clone(&repos.items),
        realm: Arc::clone(&repos.realm),
    };
    let server = start(repos).await;
    let (mut client, _, account) = alice_in_world(&server).await;
    let base = players(&server, ONE).await[0].save.sent;
    gated.holding.store(true, Ordering::Release);
    step_to(&server, &mut client, 13).await;
    command(&server, "channel.move", "channel=9 player=aliceHero").await;
    let deadline = Instant::now() + CLOSE_WAIT;
    while gated.entered.load(Ordering::Acquire) == 0 {
        assert!(Instant::now() < deadline, "save 1 reaches the repository");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    step_to(&server, &mut client, 12).await;
    command(&server, "channel.move", "channel=2 player=aliceHero").await;
    step_to(&server, &mut client, 14).await;
    command(&server, "channel.move", "channel=9 player=aliceHero").await;
    players_until(&server, ONE, |p| p.first().is_some_and(|p| p.save.sent == base + 3)).await;
    let quiet = client.recv_within(Duration::from_millis(200)).await;
    assert!(
        matches!(quiet, Err(ClientError::TimedOut)),
        "no move while the newer save is not written: {quiet:?}"
    );
    (server, client, gated, account)
}

async fn a_move_whose_save_is_replaced_waits_for_the_newer_one(repos: Repositories) {
    let characters = Arc::clone(&repos.characters);
    let (server, mut client, gated, account) = a_move_behind_a_replaced_save(repos).await;
    // Saves 1 and 3 are written: the move goes on, and the target loads save 3's place.
    gated.holding.store(false, Ordering::Release);
    gated.gate.add_permits(8);
    let port = server.server.channel_addr(2).port();
    assert_eq!(
        client.wait_for("mz", CLOSE_WAIT).await.unwrap(),
        format!("mz 127.0.0.1 {port} 0")
    );
    assert_eq!(client.recv().await.unwrap(), "it 3");
    assert!(client.closed_within(CLOSE_WAIT).await);
    let stored = characters
        .character_in_slot(account, CharacterSlot::new(0))
        .await
        .unwrap()
        .unwrap();
    let at = stored.stats.position;
    assert_eq!((at.map, at.x, at.y), (TOWN, 14, 6));
    server.stop().await;
}

async fn a_move_whose_save_is_replaced_by_one_that_fails_is_cancelled(repos: Repositories) {
    let (server, mut client, gated, _) = a_move_behind_a_replaced_save(repos).await;
    // Saves 1 and 3 are refused: the move is cancelled, the player stays on channel 1, dirty again.
    gated.refusing.store(true, Ordering::Release);
    gated.holding.store(false, Ordering::Release);
    gated.gate.add_permits(8);
    let still = players_until(&server, ONE, |p| {
        p.first()
            .is_some_and(|p| p.save.answered == p.save.sent && p.save.dirty)
    })
    .await;
    assert_eq!(still[0].position, Some((TOWN, CellPos::new(14, 6))));
    let quiet = client.recv_within(Duration::from_millis(200)).await;
    assert!(matches!(quiet, Err(ClientError::TimedOut)), "no move: {quiet:?}");
    assert!(players(&server, TWO).await.is_empty());
    gated.refusing.store(false, Ordering::Release);
    server.stop().await;
}

async fn a_channel_move_saves_then_sends_the_client_to_the_target_channel(repos: Repositories) {
    let server = start(repos.clone()).await;
    let (mut client, granted, account) = alice_in_world(&server).await;
    step_aside(&server, &mut client).await;

    let answer = command(&server, "channel.move", "channel=2 player=aliceHero").await;
    assert!(answer.starts_with(r#"{"player":"aliceHero","character":"#), "{answer}");
    assert!(answer.ends_with(r#","channel":2}"#), "{answer}");
    // The save first (the host waits for it), then `mz` with channel 2's address and the character's slot, `it 3`,
    // and the end of the connection.
    let port = server.server.channel_addr(2).port();
    assert_eq!(
        client.wait_for("mz", CLOSE_WAIT).await.unwrap(),
        format!("mz 127.0.0.1 {port} 0")
    );
    assert_eq!(client.recv().await.unwrap(), "it 3");
    assert!(client.closed_within(CLOSE_WAIT).await);
    let stored = repos
        .characters
        .character_in_slot(account, CharacterSlot::new(0))
        .await
        .unwrap()
        .unwrap();
    let at = stored.stats.position;
    assert_eq!((at.map, at.x, at.y), (TOWN, 13, 6));
    players_until(&server, ONE, <[PlayerView]>::is_empty).await;

    // Channel 2 takes the key with `DAC`; `game_start` puts the character where the save left it.
    let key = granted.key;
    let mut moved = ChannelClient::connect_with_lines(
        server.server.channel_addr(2),
        &key.get().to_string(),
        key,
        &["DAC alice 0 0"],
        granted.region,
    )
    .await
    .unwrap();
    assert_eq!(moved.recv().await.unwrap(), "OK");
    moved.send("game_start").await.unwrap();
    let at = moved.wait_for("at", CLOSE_WAIT).await.unwrap();
    assert!(at.starts_with("at 1 1 13 6 "), "{at}");
    let there = players_until(&server, TWO, |p| p.len() == 1).await;
    assert_eq!(there[0].position, Some((TOWN, CellPos::new(13, 6))));
    assert_eq!(there[0].channel, TWO);
    server.stop().await;
}

async fn a_move_to_a_channel_the_world_cannot_send_the_client_to_is_refused(repos: Repositories) {
    let server = start(repos).await;
    let (mut client, _, _) = alice_in_world(&server).await;
    // No shard owns channel 9: the command answers (the system does not know the realm's channels), the host refuses
    // the move after the save, and the player stays.
    command(&server, "channel.move", "channel=9 player=aliceHero").await;
    let quiet = client.recv_within(Duration::from_millis(200)).await;
    assert!(matches!(quiet, Err(ClientError::TimedOut)), "{quiet:?}");
    step_aside(&server, &mut client).await;
    let players = players(&server, ONE).await;
    assert_eq!(players.len(), 1);
    assert_eq!(players[0].position, Some((TOWN, CellPos::new(13, 6))));
    server.stop().await;
}

async fn a_save_that_is_not_written_cancels_the_move(repos: Repositories) {
    let refused = Arc::new(RefusedSaves {
        inner: Arc::clone(&repos.characters),
        refusing: AtomicBool::new(false),
    });
    let repos = Repositories {
        accounts: Arc::clone(&repos.accounts),
        characters: Arc::clone(&refused) as Arc<dyn CharacterRepository>,
        items: Arc::clone(&repos.items),
        realm: Arc::clone(&repos.realm),
    };
    let server = start(repos).await;
    let (mut client, _, _) = alice_in_world(&server).await;
    step_aside(&server, &mut client).await;
    refused.refusing.store(true, Ordering::Release);
    command(&server, "channel.move", "channel=2 player=aliceHero").await;
    // The save is refused: no ticket, no `mz`; the player stays on channel 1, dirty again.
    let still = players_until(&server, ONE, |p| p.first().is_some_and(|p| p.save.dirty)).await;
    assert_eq!(still[0].position, Some((TOWN, CellPos::new(13, 6))));
    assert!(matches!(
        client.recv_within(Duration::from_millis(200)).await,
        Err(ClientError::TimedOut)
    ));
    assert!(players(&server, TWO).await.is_empty());
    refused.refusing.store(false, Ordering::Release);
    server.stop().await;
}
