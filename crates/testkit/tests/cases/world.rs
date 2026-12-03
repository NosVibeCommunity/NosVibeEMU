//! The lobby and the real world's runtime over TCP (`docs/spec/world/saves.md`): a client enters a map and gets the
//! map join packets, its packet lines reach its shard in order, saves follow the manual clock, the final save is
//! durable before the session ends, a new login takes over a character whose old session still saves it (sessions
//! open question 7), and the stop saves everyone, so a restart puts the character back.
//!
//! The systems are a probe (the real ones come with tasks 2.6–2.9): it fills the `at` and `c_map` slots of the map
//! join with the real packets and echoes a test packet.

use crate::support::{CLOSE_WAIT, both_backends};
use game_api::{MapJoinSlot, PacketError, Registrar, RegistryBuilder};
use ids::{AccountId, ChannelId, CharacterId, CharacterSlot, MapId};
use lobby::LobbyConfig;
use packets::world::map::{ClientMap, MapArrival};
use persistence::{
    Character, CharacterRepository, CharacterSnapshot, CreateCharacterError, NewCharacter, RepoFuture, Repositories,
    SaveCharacterError, Timestamp,
};
use runtime::{PlayerView, RuntimeConfig};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use testkit::client;
use testkit::harness::{WorldServer, test_config};
use tokio::sync::Semaphore;
use tokio::time::Instant;

both_backends!(
    a_client_enters_its_map,
    packet_lines_reach_the_shard_in_order,
    a_periodic_save_follows_the_manual_clock,
    the_session_ends_after_the_final_save,
    an_empty_map_winds_down_on_the_manual_clock,
    a_new_login_takes_over_a_character_still_saving,
    the_stop_saves_everyone_and_a_restart_puts_them_back,
);

const ONE: ChannelId = ChannelId::new(1);
/// The world settings' save interval and map idle time (synthetic content, `world.toml`).
const FIVE_MINUTES: u64 = 300_000;

/// Fills the `at` and `c_map` slots with the real packets, and answers `echo <text>` with `echo <text>`.
fn probe(r: &mut Registrar<'_>) {
    r.map_join(MapJoinSlot::At, |ctx, player| {
        let Some((character, at)) = ctx.player(player).and_then(|p| Some((p.character, p.location()?))) else {
            return;
        };
        let arrival = MapArrival {
            character,
            map: at.map,
            x: at.cell.x,
            y: at.cell.y,
            direction: 2,
            gm_flag: 0,
            music: 0,
            unknown_7: -1,
        };
        ctx.send(player, &arrival);
    });
    r.map_join(MapJoinSlot::MapName, |ctx, player| {
        ctx.send(
            player,
            &ClientMap {
                unknown_0: 0,
                name_id: 0,
                entering: true,
            },
        );
    });
    r.packet("echo", |ctx, player, line| {
        let text = line.split_once(' ').map_or("", |(_, text)| text);
        if text.is_empty() {
            return Err(PacketError::NotNow);
        }
        ctx.send_text(player, &format!("echo {text}"));
        Ok(())
    });
}

fn registry() -> Arc<game_api::Registry> {
    let mut builder = RegistryBuilder::new();
    builder.add("probe", probe);
    Arc::new(builder.build().unwrap())
}

fn lobby_config() -> LobbyConfig {
    let mut config = test_config();
    config.creation_cooldown = Duration::ZERO;
    config
}

async fn start(repos: Repositories) -> WorldServer {
    start_with(repos, lobby_config()).await
}

async fn start_with(repos: Repositories, config: LobbyConfig) -> WorldServer {
    let world = WorldServer::world_config(&config);
    start_world(repos, config, &world).await
}

async fn start_world(repos: Repositories, config: LobbyConfig, world: &RuntimeConfig) -> WorldServer {
    WorldServer::start(config, repos, registry(), world)
        .await
        .expect("binding loopback ports")
}

/// The players of channel 1's shard.
async fn players(server: &WorldServer) -> Vec<PlayerView> {
    server.runtime.inspect(ONE).await.unwrap().players
}

/// Waits until `check` holds for the players of channel 1, at most [`CLOSE_WAIT`].
async fn players_until(server: &WorldServer, check: impl Fn(&[PlayerView]) -> bool) -> Vec<PlayerView> {
    let deadline = Instant::now() + CLOSE_WAIT;
    loop {
        let players = players(server).await;
        if check(&players) {
            return players;
        }
        assert!(Instant::now() < deadline, "{players:?}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// The stored character in slot 0 of `account`.
async fn stored(repos: &Repositories, account: AccountId) -> Character {
    repos
        .characters
        .character_in_slot(account, CharacterSlot::new(0))
        .await
        .unwrap()
        .unwrap()
}

/// Waits until the stored character of `account` has save version `version` at least.
async fn stored_until(repos: &Repositories, account: AccountId, version: u64) -> Character {
    let deadline = Instant::now() + CLOSE_WAIT;
    loop {
        let character = stored(repos, account).await;
        if character.save_version >= version {
            return character;
        }
        assert!(Instant::now() < deadline, "save version {}", character.save_version);
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Where a player stands.
fn position(player: &PlayerView) -> (MapId, u16, u16) {
    let (map, cell) = player.position.unwrap();
    (map, cell.x, cell.y)
}

/// Where a stored character stands.
fn stored_position(character: &Character) -> (MapId, u16, u16) {
    let at = character.stats.position;
    (at.map, at.x, at.y)
}

/// A new character's stored cell (map 1, 78, 109) is outside the synthetic town, so the engine places it on a random
/// walkable cell of the map (reference server, character load) and the player is dirty: its first save writes that
/// cell.
async fn a_client_enters_its_map(repos: Repositories) {
    let server = start(repos).await;
    server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    let at = client.wait_for("at", CLOSE_WAIT).await.unwrap();
    let at: MapArrival = client::decode(&at).unwrap();
    let c_map = client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    assert!(client::decode::<ClientMap>(&c_map).unwrap().entering);

    let players = players_until(&server, |p| p.len() == 1).await;
    let player = &players[0];
    assert_eq!(at.character, player.character);
    assert_eq!((at.map, at.x, at.y), position(player));
    assert_eq!(at.map, MapId::new(1));
    assert!(player.save.dirty, "placed away from its stored cell");
    client.close().await;
    server.stop().await;
}

async fn packet_lines_reach_the_shard_in_order(repos: Repositories) {
    let server = start(repos).await;
    server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    for n in 0..50 {
        client.send(&format!("echo {n}")).await.unwrap();
    }
    // An unknown header and a malformed line are counted and dropped; the connection stays.
    client.send("nonsense 1 2 3").await.unwrap();
    client.send("echo").await.unwrap();
    client.send("echo last").await.unwrap();
    for n in 0..50 {
        assert_eq!(client.recv().await.unwrap(), format!("echo {n}"));
    }
    assert_eq!(client.recv().await.unwrap(), "echo last");
    let stats = server.runtime.inspect(ONE).await.unwrap().stats;
    assert_eq!(stats.unknown_packets, 1);
    assert_eq!(stats.refused_packets, 1);
    assert_eq!(stats.packets, 52);
    client.close().await;
    server.stop().await;
}

/// Plan D28: every `save_interval_seconds` (content), the first at a random point within the first interval. On the
/// manual clock nothing is saved until time moves.
async fn a_periodic_save_follows_the_manual_clock(repos: Repositories) {
    let server = start(repos.clone()).await;
    let account = server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let player = players_until(&server, |p| p.len() == 1).await.remove(0);
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert_eq!(stored(&repos, account).await.save_version, 0, "time stands still");

    server.runtime.advance_clock(FIVE_MINUTES).unwrap();
    let saved = stored_until(&repos, account, 1).await;
    assert_eq!(saved.save_version, 1);
    assert_eq!(stored_position(&saved), position(&player));
    let player = players_until(&server, |p| p.first().is_some_and(|p| p.save.confirmed == 1)).await;
    assert!(!player[0].save.dirty);
    client.close().await;
    server.stop().await;
}

/// D22: the session stays leaving until the final save is durable; a new login of the account waits for it, so the
/// character it loads stands where the world left it.
async fn the_session_ends_after_the_final_save(repos: Repositories) {
    let server = start(repos.clone()).await;
    let account = server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let player = players_until(&server, |p| p.len() == 1).await.remove(0);
    client.close().await;
    // The shard handled the exit: the session is leaving.
    players_until(&server, <[PlayerView]>::is_empty).await;

    // The login waits for the exit, which waits for the final save.
    let granted = server.server.login("alice", "secret").await.unwrap().granted().unwrap();
    let saved = stored(&repos, account).await;
    assert_eq!(saved.save_version, 1);
    assert_eq!(stored_position(&saved), position(&player));
    assert!(players(&server).await.is_empty());

    // Back in the world, where it left.
    let (mut again, _) = server.server.enter_with(&granted, "alice", "secret", 1).await.unwrap();
    again.enter_world(0).await.unwrap();
    let at: MapArrival = client::decode(&again.wait_for("at", CLOSE_WAIT).await.unwrap()).unwrap();
    assert_eq!((at.map, at.x, at.y), position(&player));
    let back = players_until(&server, |p| p.len() == 1).await.remove(0);
    assert!(!back.save.dirty, "it stands where it was saved");
    assert_eq!(back.save.version, 1);
    again.close().await;
    server.stop().await;
}

/// Plan, "Maps": the last player leaving makes the instance warm; `map_idle_seconds` later (content) it is dropped.
async fn an_empty_map_winds_down_on_the_manual_clock(repos: Repositories) {
    let server = start(repos).await;
    server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    client.close().await;
    players_until(&server, <[PlayerView]>::is_empty).await;
    assert_eq!(server.runtime.inspect(ONE).await.unwrap().instances, 1, "warm");
    server.runtime.advance_clock(FIVE_MINUTES - 1).unwrap();
    assert_eq!(server.runtime.inspect(ONE).await.unwrap().instances, 1);
    server.runtime.advance_clock(1).unwrap();
    // The wake is handled before the inspection, which comes after it in the shard's inbox.
    assert_eq!(server.runtime.inspect(ONE).await.unwrap().instances, 0, "cold");
    server.stop().await;
}

/// The characters of a backend, whose saves can be held (each waits for a permit) to play a database that hangs.
struct HeldSaves {
    inner: Arc<dyn CharacterRepository>,
    holding: AtomicBool,
    gate: Semaphore,
}

impl CharacterRepository for HeldSaves {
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
            if self.holding.load(Ordering::Acquire) {
                self.gate.acquire().await.unwrap().forget();
            }
            self.inner.save_character(snapshot, version).await
        })
    }
}

/// Sessions open question 7: the final save hangs past the lobby's wait for a leaving session (1 s here); the account
/// signs in again and takes the character. The new session enters (no duplicate), and its saves carry versions above
/// the old session's, so the old save landing late does not overwrite the new state.
async fn a_new_login_takes_over_a_character_still_saving(repos: Repositories) {
    let held = Arc::new(HeldSaves {
        inner: Arc::clone(&repos.characters),
        holding: AtomicBool::new(false),
        gate: Semaphore::new(0),
    });
    let repos = Repositories {
        accounts: Arc::clone(&repos.accounts),
        characters: Arc::clone(&held) as Arc<dyn CharacterRepository>,
    };
    let mut config = lobby_config();
    config.timeouts.leave = Duration::from_secs(1);
    let server = start_with(repos.clone(), config).await;
    let account = server.server.account("alice", "secret").await;
    let mut old = server.in_world("alice", "secret", 1).await.unwrap();
    old.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let old_session = players_until(&server, |p| p.len() == 1).await[0].session;

    // The database hangs; the final save (version 1) waits.
    held.holding.store(true, Ordering::Release);
    old.close().await;
    players_until(&server, <[PlayerView]>::is_empty).await;
    assert!(!server.runtime.saves_idle());

    // The login waits out the leave bound, then the new session takes the character.
    let started = Instant::now();
    let mut new = server.in_world("alice", "secret", 1).await.unwrap();
    assert!(
        started.elapsed() >= Duration::from_millis(900),
        "the login waited for the leaving session"
    );
    new.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let player = players_until(&server, |p| p.len() == 1).await.remove(0);
    assert_ne!(player.session, old_session);
    assert_eq!(player.save.version, 1, "it starts above the old session's final save");
    assert!(
        player.save.dirty,
        "its stored cell was never saved, so it was placed anew"
    );

    // The new session saves version 2; the old save lands, whatever the order, and the newest state stays.
    server.runtime.advance_clock(FIVE_MINUTES).unwrap();
    held.holding.store(false, Ordering::Release);
    held.gate.add_permits(2);
    let saved = stored_until(&repos, account, 2).await;
    assert_eq!(saved.save_version, 2);
    assert_eq!(stored_position(&saved), position(&player));
    new.close().await;
    server.stop().await;
}

/// Plan D28 and sessions.md §7: the stop saves everyone before the database closes; after a restart the character is
/// back where it stood.
async fn the_stop_saves_everyone_and_a_restart_puts_them_back(repos: Repositories) {
    let server = start(repos.clone()).await;
    let account = server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let player = players_until(&server, |p| p.len() == 1).await.remove(0);
    let (_, world) = server.stop().await;
    assert!(
        world.saves_drained && world.shards_late == 0 && world.threads_stuck == 0,
        "{world:?}"
    );
    let saved = stored(&repos, account).await;
    assert_eq!((saved.save_version, stored_position(&saved)), (1, position(&player)));

    let server = start(repos).await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    let at: MapArrival = client::decode(&client.wait_for("at", CLOSE_WAIT).await.unwrap()).unwrap();
    assert_eq!((at.map, at.x, at.y), position(&player));
    client.close().await;
    server.stop().await;
}
