//! The lobby and the real world's runtime over TCP (`docs/spec/world/saves.md`): a client enters a map and gets the
//! map join packets, its packet lines reach its shard in order, saves follow the manual clock, the final save is
//! durable before the session ends, a new login takes over a character whose old session still saves it (sessions
//! open question 7), and the stop saves everyone, so a restart puts the character back.
//!
//! The systems are a probe (the real ones come with tasks 2.6–2.9): it fills the `at` and `c_map` slots of the map
//! join with the real packets and echoes a test packet.

use crate::support::{CLOSE_WAIT, both_backends};
use control::{CallError, CommandsBuilder, Control, Mode};
use game_api::{
    Access, ChatForm, CommandError, CommandSpec, DisconnectReason, MapJoinSlot, PacketError, Param, ParamKind,
    Registrar, RegistryBuilder, Request, Role, SystemTimer, TimerTarget,
};
use ids::{AccountId, ChannelId, CharacterId, CharacterSlot, MapId};
use lobby::LobbyConfig;
use packets::world::map::{ClientMap, MapArrival};
use persistence::{
    Character, CharacterRepository, CharacterSnapshot, CreateCharacterError, NewCharacter, ReplaceAccount,
    ReplaceCharactersError, Replaced, RepoFuture, Repositories, SaveCharacterError, Timestamp,
};
use runtime::{PlayerView, RuntimeConfig, RuntimeError, ShardView};
use serde_json::Value;
use shard::CommandCaller;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;
use testkit::client;
use testkit::harness::{WorldServer, test_config};
use tokio::sync::Semaphore;
use tokio::task::JoinHandle;
use tokio::time::Instant;
use world::GameTime;

both_backends!(
    a_client_enters_its_map,
    packet_lines_reach_the_shard_in_order,
    a_periodic_save_follows_the_manual_clock,
    the_session_ends_after_the_final_save,
    an_empty_map_winds_down_on_the_manual_clock,
    a_new_login_takes_over_a_character_still_saving,
    a_save_landing_between_select_and_game_start_is_where_the_character_enters,
    the_stop_saves_everyone_and_a_restart_puts_them_back,
    leaving_waits_for_a_save_still_in_flight,
    a_last_packet_before_the_disconnect_is_in_the_final_save,
    an_entry_overtaken_by_the_stop_is_refused_and_let_go,
    a_poisoned_shard_ends_its_sessions_and_refuses_new_ones,
    a_takeover_refused_by_a_shard_that_poisons_leaves_the_older_save_alone,
    an_entry_whose_takeover_poisons_the_shard_is_refused,
    a_held_answer_shows_once_its_save_is_stored,
    a_takeover_drops_a_held_answer_and_enters_with_its_outcome,
);

/// Cases that do not depend on the storage backend.
mod host {
    #[test]
    fn a_last_notice_reaches_the_client_before_the_world_disconnects_it() {
        crate::support::on_memory(super::a_last_notice_reaches_the_client_before_the_world_disconnects_it);
    }

    #[test]
    fn wakes_run_in_inbox_order_each_at_its_own_time() {
        crate::support::on_memory(super::wakes_run_in_inbox_order_each_at_its_own_time);
    }

    #[test]
    fn a_full_inbox_refuses_commands_and_entries_but_takes_exits() {
        crate::support::on_memory(super::a_full_inbox_refuses_commands_and_entries_but_takes_exits);
    }

    #[test]
    fn clock_advances_are_refused_while_a_stalled_shard_has_no_room() {
        crate::support::on_memory(super::clock_advances_are_refused_while_a_stalled_shard_has_no_room);
    }

    #[test]
    fn clock_changes_take_effect_in_inbox_order_and_time_never_goes_back() {
        crate::support::on_memory(super::clock_changes_take_effect_in_inbox_order_and_time_never_goes_back);
    }

    #[test]
    fn a_clock_change_runs_all_it_made_due_before_the_next_message() {
        crate::support::on_memory(super::a_clock_change_runs_all_it_made_due_before_the_next_message);
    }

    #[test]
    fn a_clock_change_across_a_day_tells_the_day_before_what_it_made_due() {
        crate::support::on_memory(super::a_clock_change_across_a_day_tells_the_day_before_what_it_made_due);
    }

    #[test]
    fn a_clock_change_answers_once_every_shard_ran_it() {
        crate::support::on_memory(super::a_clock_change_answers_once_every_shard_ran_it);
    }

    #[test]
    fn a_command_answer_waits_for_its_shards_flush() {
        crate::support::on_memory(super::a_command_answer_waits_for_its_shards_flush);
    }

    #[test]
    fn an_injected_line_is_answered_after_its_steps_flush() {
        crate::support::on_memory(super::an_injected_line_is_answered_after_its_steps_flush);
    }

    #[test]
    fn a_leaving_session_is_listed_with_its_name_and_save_until_its_final_save() {
        crate::support::on_memory(super::a_leaving_session_is_listed_with_its_name_and_save_until_its_final_save);
    }

    #[test]
    fn an_entry_refused_by_a_full_inbox_takes_nothing_from_the_older_session() {
        crate::support::on_memory(super::an_entry_refused_by_a_full_inbox_takes_nothing_from_the_older_session);
    }

    #[test]
    fn an_entry_on_another_shard_waits_for_a_busy_shard_to_handle_the_older_exit() {
        crate::support::on_memory(super::an_entry_on_another_shard_waits_for_a_busy_shard_to_handle_the_older_exit);
    }

    #[test]
    fn an_entry_on_the_busy_shard_follows_the_older_exit() {
        crate::support::on_memory(super::an_entry_on_the_busy_shard_follows_the_older_exit);
    }

    #[test]
    fn metrics_report_the_counters_of_the_last_completed_step() {
        crate::support::on_memory(super::metrics_report_the_counters_of_the_last_completed_step);
    }

    #[test]
    fn a_keep_alive_before_the_flush_does_not_lose_the_last_notice() {
        crate::support::on_memory(super::a_keep_alive_before_the_flush_does_not_lose_the_last_notice);
    }
}

const ONE: ChannelId = ChannelId::new(1);
const TWO: ChannelId = ChannelId::new(2);
/// The world settings' save interval and map idle time (synthetic content, `world.toml`).
const FIVE_MINUTES: u64 = 300_000;

/// Set by a test to stop a shard thread inside the `stall` command, so that messages pile up in its inbox in an
/// order the test chooses ([`stall`]).
static STALL: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// While it lives, the `stall` command waits.
struct Stalled;

impl Drop for Stalled {
    fn drop(&mut self) {
        *STALL.0.lock().unwrap() = false;
        STALL.1.notify_all();
    }
}

/// A second gate like [`STALL`], for the `hold` command: a test holds the thread at a second point of the same step.
static HOLD: (Mutex<bool>, Condvar) = (Mutex::new(false), Condvar::new());

/// While it lives, the `hold` command waits.
struct Held;

impl Held {
    fn new() -> Self {
        *HOLD.0.lock().unwrap() = true;
        Self
    }
}

impl Drop for Held {
    fn drop(&mut self) {
        *HOLD.0.lock().unwrap() = false;
        HOLD.1.notify_all();
    }
}

/// The shard's day as the `day_timer` command's timer saw it when it ran (`u32::MAX`: it did not run yet).
static DAY_SEEN: AtomicU32 = AtomicU32::new(u32::MAX);

/// While set, a player leaving the world breaks the engine ([`Bomb`]).
static POISON_ON_LEAVE: AtomicBool = AtomicBool::new(false);

/// A panic payload whose drop panics again: dropped by the shard core after the fault was contained, it escapes the
/// core as an engine panic would (`docs/spec/world/saves.md` §6).
struct Bomb;

impl Drop for Bomb {
    fn drop(&mut self) {
        panic!("the engine broke");
    }
}

/// The start cell of the synthetic content (`world.toml`).
const START: (u16, u16) = (12, 6);

content::declare_reads!(
    struct ProbeReads {
        WorldSettings: ReadAtUse,
    }
);

/// Fills the `at` and `c_map` slots with the real packets, places a new character on the start cell, answers
/// `echo <text>` with `echo <text>`, says `bye` and has itself disconnected on `bye`, breaks the engine on `poison`,
/// has a `stall` command that waits for [`STALL`], and a `timers` command that schedules timers that do nothing.
fn probe(r: &mut Registrar<'_>) {
    r.reads::<ProbeReads>();
    r.command(CommandSpec {
        name: "timers",
        summary: "schedules `count` timers due in `ms` that do nothing",
        aliases: &[],
        params: const {
            &[
                Param::required("count", ParamKind::Integer, "how many"),
                Param::required("ms", ParamKind::Integer, "when"),
            ]
        },
        reach: game_api::Reach::Every,
        chat: ChatForm::Generic,
        access: Access {
            role: Role::Administrator,
            changes_state: true,
        },
        handler: |ctx, call| {
            let args = call.args();
            let usage = |_| CommandError::Usage("timers <count> <ms>");
            let count = args.required_number::<u64>("count").map_err(usage)?;
            let ms = args.required_number::<u64>("ms").map_err(usage)?;
            for n in 0..count {
                let timer = SystemTimer {
                    handler: |_, _, _| {},
                    target: TimerTarget::Shard,
                    data: n,
                };
                ctx.schedule(ms, timer);
            }
            Ok(String::new())
        },
    });
    r.command(CommandSpec {
        name: "day_timer",
        summary: "schedules a timer due in `ms` that notes the shard's day when it runs",
        aliases: &[],
        params: const { &[Param::required("ms", ParamKind::Integer, "when")] },
        reach: game_api::Reach::Every,
        chat: ChatForm::Generic,
        access: Access {
            role: Role::Administrator,
            changes_state: true,
        },
        handler: |ctx, call| {
            let ms = call
                .args()
                .required_number::<u64>("ms")
                .map_err(|_| CommandError::Usage("day_timer <ms>"))?;
            let timer = SystemTimer {
                handler: |ctx, _, _| DAY_SEEN.store(ctx.world().day(), Ordering::Release),
                target: TimerTarget::Shard,
                data: 0,
            };
            ctx.schedule(ms, timer);
            Ok(String::new())
        },
    });
    r.command(CommandSpec {
        name: "day",
        summary: "the shard's day",
        aliases: &[],
        params: &[],
        reach: game_api::Reach::Every,
        chat: ChatForm::Generic,
        access: Access {
            role: Role::Administrator,
            changes_state: false,
        },
        handler: |ctx, _| Ok(ctx.world().day().to_string()),
    });
    r.placement(|ctx, _, arrival| {
        if arrival.never_saved {
            let start = ctx.view::<ProbeReads>().world().start();
            content::Place {
                map: start.map,
                cell: start.cell,
            }
        } else {
            content::Place {
                map: arrival.map,
                cell: arrival.cell,
            }
        }
    });
    r.packet("bye", |ctx, player, _| {
        ctx.send_text(player, "bye");
        ctx.request(Request::Disconnect {
            player,
            reason: DisconnectReason::Kicked,
        });
        Ok(())
    });
    r.packet("poison", |_, _, _| std::panic::panic_any(Bomb));
    // A durable action (D141): `attempt <delta>` changes the gold and holds its answer until its save is stored.
    r.packet("attempt", |ctx, player, line| {
        let delta: i64 = line
            .split(' ')
            .nth(1)
            .and_then(|w| w.parse().ok())
            .ok_or(PacketError::NotNow)?;
        if ctx.durable(player).is_err() {
            ctx.send_text_now(player, "echo busy");
            return Ok(());
        }
        let gold = ctx
            .change_gold(player, delta, "test attempt", None)
            .map_err(|_| PacketError::NotNow)?;
        ctx.hold(player).send_text(&format!("echo held {gold}"));
        Ok(())
    });
    r.on(game_api::EventKind::LeavingWorld, |_, _| {
        if POISON_ON_LEAVE.load(Ordering::Acquire) {
            std::panic::panic_any(Bomb);
        }
    });
    // Steps to the first walkable neighbour cell (a stand-in for `walk`).
    r.packet("nudge", |ctx, player, _| {
        let at = ctx
            .player(player)
            .and_then(|p| p.location())
            .ok_or(PacketError::NotNow)?;
        let (x, y) = (at.cell.x, at.cell.y);
        let neighbours = [
            (x.wrapping_add(1), y),
            (x.wrapping_sub(1), y),
            (x, y.wrapping_add(1)),
            (x, y.wrapping_sub(1)),
        ];
        for (x, y) in neighbours {
            if ctx.move_player(player, content::CellPos { x, y }).is_ok() {
                return Ok(());
            }
        }
        Err(PacketError::NotNow)
    });
    r.command(CommandSpec {
        name: "stall",
        summary: "waits until the test lets the shard go on",
        aliases: &[],
        params: &[],
        reach: game_api::Reach::Every,
        chat: ChatForm::Generic,
        access: Access {
            role: Role::Administrator,
            changes_state: false,
        },
        handler: |_, _| {
            let mut stalled = STALL.0.lock().unwrap();
            while *stalled {
                stalled = STALL.1.wait(stalled).unwrap();
            }
            Ok(String::new())
        },
    });
    r.command(CommandSpec {
        name: "hold",
        summary: "waits until the test lets the shard go on (a second gate)",
        aliases: &[],
        params: &[],
        reach: game_api::Reach::Every,
        chat: ChatForm::Generic,
        access: Access {
            role: Role::Administrator,
            changes_state: false,
        },
        handler: |_, _| {
            let mut held = HOLD.0.lock().unwrap();
            while *held {
                held = HOLD.1.wait(held).unwrap();
            }
            Ok(String::new())
        },
    });
    r.map_join(MapJoinSlot::At, |ctx, player| {
        let Some((character, at)) = ctx.player(player).and_then(|p| Some((p.character(), p.location()?))) else {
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

/// A new character starts on the start cell (the probe's placement), away from its stored cell (map 1, 78, 109), so
/// the player is dirty: its first save writes that cell.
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
/// `sessions.md` §5: the lines a connection sent before it ended are handled before the exit, so the final save holds
/// them (a last `walk` before a disconnect is not lost).
async fn a_last_packet_before_the_disconnect_is_in_the_final_save(repos: Repositories) {
    let server = start(repos.clone()).await;
    let account = server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let placed = position(&players_until(&server, |p| p.len() == 1).await[0]);
    client.send("nudge").await.unwrap();
    client.close().await;
    players_until(&server, <[PlayerView]>::is_empty).await;

    // The login waits for the exit, which waits for the final save.
    server.server.login("alice", "secret").await.unwrap().granted().unwrap();
    let (map, x, y) = stored_position(&stored(&repos, account).await);
    assert_eq!(map, placed.0);
    assert_eq!(
        x.abs_diff(placed.1) + y.abs_diff(placed.2),
        1,
        "the nudge is saved: {placed:?} -> {x} {y}"
    );
    server.stop().await;
}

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
        items: Arc::clone(&repos.items),
        realm: Arc::clone(&repos.realm),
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
    assert!(player.save.dirty, "never saved: placed anew");
    assert_eq!(
        position(&player),
        (MapId::new(1), START.0, START.1),
        "the old session's save is still in flight, so the character is still new: it starts on the start cell"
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

/// Council E2, saves.md §4: the lobby reads the row at `select` (version 1) while the old session's final save
/// (version 2, one cell further) still hangs; the save lands before `game_start`. The character enters where that save
/// put it, under its version and clean, not on the cell of the row read, which nothing would ever correct.
async fn a_save_landing_between_select_and_game_start_is_where_the_character_enters(repos: Repositories) {
    let held = Arc::new(HeldSaves {
        inner: Arc::clone(&repos.characters),
        holding: AtomicBool::new(false),
        gate: Semaphore::new(0),
    });
    let repos = Repositories {
        accounts: Arc::clone(&repos.accounts),
        characters: Arc::clone(&held) as Arc<dyn CharacterRepository>,
        items: Arc::clone(&repos.items),
        realm: Arc::clone(&repos.realm),
    };
    let mut config = lobby_config();
    config.timeouts.leave = Duration::from_secs(1);
    let server = start_with(repos.clone(), config).await;
    let account = server.server.account("alice", "secret").await;
    let mut old = server.in_world("alice", "secret", 1).await.unwrap();
    old.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    server.runtime.advance_clock(FIVE_MINUTES).unwrap();
    let first = stored_until(&repos, account, 1).await;
    old.send("nudge").await.unwrap();
    let nudged = players_until(&server, |p| {
        p.first().is_some_and(|p| position(p) != stored_position(&first))
    })
    .await
    .remove(0);

    // The database hangs; the final save (version 2) waits past the leave bound.
    held.holding.store(true, Ordering::Release);
    old.close().await;
    players_until(&server, <[PlayerView]>::is_empty).await;
    let granted = server.server.login("alice", "secret").await.unwrap().granted().unwrap();
    let (mut new, _) = server.server.enter_with(&granted, "alice", "secret", 1).await.unwrap();
    new.send("select 0").await.unwrap();
    assert_eq!(new.recv().await.unwrap(), "OK", "the row is read at version 1");

    held.holding.store(false, Ordering::Release);
    held.gate.add_permits(1);
    assert_eq!(
        stored_position(&stored_until(&repos, account, 2).await),
        position(&nudged)
    );
    // The worker has answered and settled the old session by now.
    tokio::time::sleep(Duration::from_millis(50)).await;
    new.send("game_start").await.unwrap();
    let at: MapArrival = client::decode(&new.wait_for("at", CLOSE_WAIT).await.unwrap()).unwrap();
    assert_eq!((at.map, at.x, at.y), position(&nudged), "where the final save put it");
    let player = players_until(&server, |p| p.len() == 1).await.remove(0);
    assert_eq!(player.save.version, 2);
    assert!(!player.save.dirty, "it stands as stored");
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

/// The shard thread of channel 1 waits in the `stall` command until the guard is dropped; returns the guard.
async fn stall(server: &WorldServer) -> Stalled {
    *STALL.0.lock().unwrap() = true;
    let guard = Stalled;
    // The command is queued and taken; its answer comes only once the guard is dropped.
    let call = server.runtime.command(ONE, "stall", "", CommandCaller::Operator);
    let _ = tokio::time::timeout(Duration::from_millis(100), call).await;
    guard
}

/// D22, saves.md §5: a periodic save (it cleared the dirty flag) is still being written when the client leaves.
/// The leave has nothing new to save, but it waits for that save: a new login of the account waits too, and then
/// loads the place the world saved.
async fn leaving_waits_for_a_save_still_in_flight(repos: Repositories) {
    let held = Arc::new(HeldSaves {
        inner: Arc::clone(&repos.characters),
        holding: AtomicBool::new(false),
        gate: Semaphore::new(0),
    });
    let repos = Repositories {
        accounts: Arc::clone(&repos.accounts),
        characters: Arc::clone(&held) as Arc<dyn CharacterRepository>,
        items: Arc::clone(&repos.items),
        realm: Arc::clone(&repos.realm),
    };
    let mut config = lobby_config();
    config.timeouts.leave = Duration::from_secs(20);
    let server = start_with(repos.clone(), config).await;
    let account = server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let player = players_until(&server, |p| p.len() == 1).await.remove(0);
    assert!(player.save.dirty);

    held.holding.store(true, Ordering::Release);
    server.runtime.advance_clock(FIVE_MINUTES).unwrap();
    players_until(&server, |p| p.first().is_some_and(|p| !p.save.dirty)).await;
    assert!(!server.runtime.saves_idle(), "the periodic save hangs");
    client.close().await;
    players_until(&server, <[PlayerView]>::is_empty).await;

    let early = tokio::time::timeout(Duration::from_millis(500), server.server.login("alice", "secret")).await;
    assert!(early.is_err(), "the login waits for the save the leave waits for");
    held.holding.store(false, Ordering::Release);
    held.gate.add_permits(1);
    server.server.login("alice", "secret").await.unwrap().granted().unwrap();
    let saved = stored(&repos, account).await;
    assert_eq!((saved.save_version, stored_position(&saved)), (1, position(&player)));
    server.stop().await;
}

/// runtime.md §6 and saves.md §3: a system's last notice before it has the world end a connection is sent before the
/// connection's output queue closes.
async fn a_last_notice_reaches_the_client_before_the_world_disconnects_it(repos: Repositories) {
    let server = start(repos).await;
    server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    client.send("bye").await.unwrap();
    assert_eq!(client.wait_for("bye", CLOSE_WAIT).await.unwrap(), "bye");
    assert!(client.closed_within(CLOSE_WAIT).await);
    server.stop().await;
}

/// saves.md §2: on the manual clock each wake runs at its own time, in inbox order. An inspection queued between two
/// advances sees the first one's effects and not the second's, even when the thread reads them all at once.
async fn wakes_run_in_inbox_order_each_at_its_own_time(repos: Repositories) {
    let server = start(repos).await;
    server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    client.close().await;
    players_until(&server, <[PlayerView]>::is_empty).await;
    // The town is warm; it winds down at five minutes.
    let guard = stall(&server).await;
    server.runtime.advance_clock(FIVE_MINUTES - 1).unwrap();
    let mut between = Box::pin(server.runtime.inspect(ONE));
    assert!(
        tokio::time::timeout(Duration::from_millis(50), &mut between)
            .await
            .is_err(),
        "queued"
    );
    server.runtime.advance_clock(1).unwrap();
    drop(guard);
    assert_eq!(
        between.await.unwrap().instances,
        1,
        "still warm at the first wake's time"
    );
    assert_eq!(
        server.runtime.inspect(ONE).await.unwrap().instances,
        0,
        "dropped at the second's"
    );
    server.stop().await;
}

/// saves.md §2: a shard's inbox admits a bounded number of messages from the outside; beyond it commands are
/// refused (`Busy`) and so are entries, while exits are always taken.
async fn a_full_inbox_refuses_commands_and_entries_but_takes_exits(repos: Repositories) {
    let config = lobby_config();
    let mut world = WorldServer::world_config(&config);
    world.inbox_limit = 2;
    let server = start_world(repos, config, &world).await;
    server.server.account("alice", "secret").await;
    server.server.account("bob", "secret").await;
    let mut alice = server.in_world("alice", "secret", 1).await.unwrap();
    alice.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    players_until(&server, |p| p.len() == 1).await;

    let guard = stall(&server).await;
    let mut queued = Vec::new();
    for _ in 0..2 {
        let mut inspect = Box::pin(server.runtime.inspect(ONE));
        assert!(
            tokio::time::timeout(Duration::from_millis(20), &mut inspect)
                .await
                .is_err()
        );
        queued.push(inspect);
    }
    assert!(matches!(server.runtime.inspect(ONE).await, Err(RuntimeError::Busy)));
    // An entry is refused too: the lobby ends bob's connection.
    let mut bob = server.in_world("bob", "secret", 1).await.unwrap();
    assert!(bob.closed_within(CLOSE_WAIT).await, "refused while the inbox is full");
    // An exit is taken all the same.
    alice.close().await;
    drop(guard);
    for inspect in queued {
        inspect.await.unwrap();
    }
    players_until(&server, <[PlayerView]>::is_empty).await;
    server.stop().await;
}

/// saves.md §2: a manual clock's wake counts against a shard's inbox bound like a command. While the shard is stalled,
/// advances fill its place and are then refused before the clock moves; once it runs again, they are taken.
async fn clock_advances_are_refused_while_a_stalled_shard_has_no_room(repos: Repositories) {
    let config = lobby_config();
    let mut world = WorldServer::world_config(&config);
    world.inbox_limit = 2;
    let server = start_world(repos, config, &world).await;
    let guard = stall(&server).await;
    let first = server.runtime.advance_clock(1_000).unwrap();
    let second = server.runtime.advance_clock(1_000).unwrap();
    assert_eq!(second.as_millis() - first.as_millis(), 1_000);
    assert!(matches!(server.runtime.advance_clock(1_000), Err(RuntimeError::Busy)));
    assert_eq!(
        server.runtime.now(),
        second,
        "a refused advance does not move the clock"
    );
    drop(guard);
    let deadline = tokio::time::Instant::now() + CLOSE_WAIT;
    while server.runtime.advance_clock(1_000).is_err() {
        assert!(tokio::time::Instant::now() < deadline, "the shard took its wakes");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    server.stop().await;
}

/// The host's commands (the clock's among them) on `server`'s runtime, development mode.
fn host_commands(server: &WorldServer) -> Arc<Control> {
    let mut commands = CommandsBuilder::new(Mode::Development);
    server.runtime.register_commands(&mut commands);
    Arc::new(Control::new(commands.build().unwrap(), server.runtime.dispatch()))
}

/// Runs a command of `control` on the network runtime, so that a test can go on while it waits.
fn spawn_command(control: &Arc<Control>, name: &'static str, args: Value) -> JoinHandle<String> {
    let control = Arc::clone(control);
    tokio::spawn(async move {
        let Value::Object(args) = args else {
            panic!("arguments are an object")
        };
        control
            .call_json(name, &args)
            .await
            .unwrap_or_else(|e| panic!("{name}: {e}"))
    })
}

/// Waits until `check` holds, at most [`CLOSE_WAIT`].
async fn until(what: &str, check: impl Fn() -> bool) {
    let deadline = Instant::now() + CLOSE_WAIT;
    while !check() {
        assert!(Instant::now() < deadline, "{what}");
        tokio::time::sleep(Duration::from_millis(2)).await;
    }
}

/// Queues an inspection of channel 1's shard behind what its inbox holds (the shard is stalled).
async fn queue_inspect(server: &WorldServer) -> Pin<Box<impl Future<Output = Result<ShardView, RuntimeError>> + '_>> {
    let mut inspect = Box::pin(server.runtime.inspect(ONE));
    assert!(
        tokio::time::timeout(Duration::from_millis(20), &mut inspect)
            .await
            .is_err(),
        "queued"
    );
    inspect
}

/// Council G5: a running clock is frozen, advanced and resumed while the shard is busy, with inspections queued
/// between the changes. Each change takes effect on the shard when it takes it from its inbox: an inspection queued
/// ahead of the freeze runs at the running time it had (not at a stale frozen time), one between two changes at the
/// first's time; the shard's time never goes back.
async fn clock_changes_take_effect_in_inbox_order_and_time_never_goes_back(repos: Repositories) {
    let config = lobby_config();
    let mut world = WorldServer::world_config(&config);
    world.clock = runtime::ClockMode::Real;
    let server = start_world(repos, config, &world).await;
    let control = host_commands(&server);
    tokio::time::sleep(Duration::from_millis(30)).await;
    let guard = stall(&server).await;
    let before = queue_inspect(&server).await;
    let freeze = spawn_command(&control, "time.freeze", serde_json::json!({}));
    until("frozen", || server.runtime.clock_mode() == runtime::ClockMode::Manual).await;
    let frozen = server.runtime.now();
    let between = queue_inspect(&server).await;
    let advance = spawn_command(&control, "time.advance", serde_json::json!({ "ms": 1000 }));
    until("advanced", || server.runtime.now() == frozen.plus_millis(1000)).await;
    let advanced = queue_inspect(&server).await;
    let resume = spawn_command(&control, "time.freeze", serde_json::json!({ "state": "off" }));
    until("resumed", || server.runtime.clock_mode() == runtime::ClockMode::Real).await;
    let resumed = queue_inspect(&server).await;
    tokio::time::sleep(Duration::from_millis(20)).await;
    assert!(!freeze.is_finished(), "a change answers once the shard ran it");
    drop(guard);

    let before = before.await.unwrap().now;
    let between = between.await.unwrap().now;
    let advanced = advanced.await.unwrap().now;
    let resumed = resumed.await.unwrap().now;
    assert!(
        before >= GameTime::from_millis(30),
        "the running time, not a stale frozen one: {before:?}"
    );
    assert!(before <= frozen, "{before:?} {frozen:?}");
    assert_eq!(between, frozen, "frozen at the time the clock showed");
    assert_eq!(advanced, frozen.plus_millis(1000));
    assert!(resumed >= advanced, "running on from the advanced time");
    for answer in [freeze, advance, resume] {
        answer.await.unwrap();
    }
    let after = server.runtime.inspect(ONE).await.unwrap().now;
    assert!(after >= resumed);
    server.stop().await;
}

/// Council J6, saves.md §2: a clock change that makes more timers due than a step fires (4096) runs every one of them
/// before the next message: an inspection queued behind it sees them all fired, and a second change queued behind
/// that cannot move the time on before they ran.
async fn a_clock_change_runs_all_it_made_due_before_the_next_message(repos: Repositories) {
    const TIMERS: u64 = 5000;
    let server = start(repos).await;
    let scheduled = server
        .runtime
        .command(
            ONE,
            "timers",
            &format!("count={TIMERS} ms=1000"),
            CommandCaller::Operator,
        )
        .await
        .unwrap();
    assert!(scheduled.is_ok(), "{scheduled:?}");
    let before = server.runtime.inspect(ONE).await.unwrap();
    let guard = stall(&server).await;
    server.runtime.advance_clock(1000).unwrap();
    let first = queue_inspect(&server).await;
    server.runtime.advance_clock(1000).unwrap();
    let second = queue_inspect(&server).await;
    drop(guard);
    let first = first.await.unwrap();
    assert_eq!(first.now, before.now.plus_millis(1000));
    assert_eq!(
        first.stats.timers - before.stats.timers,
        TIMERS,
        "every timer due by the change's time ran before the inspection queued after it"
    );
    let second = second.await.unwrap();
    assert_eq!(second.now, before.now.plus_millis(2000));
    assert_eq!(second.stats.timers, first.stats.timers);
    server.stop().await;
}

/// Council P6A (S8b): a manual clock change that crosses into a new day tells the shard the day before it runs the
/// work the change made due: a timer due on the new day sees the new day (the daily refill comes before a drain tick
/// of that day).
async fn a_clock_change_across_a_day_tells_the_day_before_what_it_made_due(repos: Repositories) {
    const DAY: u64 = 86_400_000;
    let server = start(repos).await;
    let day = || async {
        let answer = server
            .runtime
            .command(ONE, "day", "", CommandCaller::Operator)
            .await
            .unwrap()
            .unwrap();
        answer.parse::<u32>().unwrap()
    };
    let before = server.runtime.inspect(ONE).await.unwrap();
    let first = day().await;
    let scheduled = server
        .runtime
        .command(ONE, "day_timer", &format!("ms={DAY}"), CommandCaller::Operator)
        .await
        .unwrap();
    assert!(scheduled.is_ok(), "{scheduled:?}");
    server.runtime.advance_clock(DAY).unwrap();
    let after = server.runtime.inspect(ONE).await.unwrap();
    assert_eq!(after.now, before.now.plus_millis(DAY));
    let seen = DAY_SEEN.load(Ordering::Acquire);
    assert_ne!(seen, u32::MAX, "the timer ran");
    assert_eq!(day().await, first + 1);
    assert_eq!(seen, first + 1, "the timer saw the new day");
    server.stop().await;
}

/// Council G4: a stalled shard whose inbox has room for the clock change and nothing more. The change is admitted;
/// its answer waits until the shard took it and ran what became due (the warm town winds down), not for a place the
/// full inbox would refuse. A poisoned shard that cannot run a change is reported.
async fn a_clock_change_answers_once_every_shard_ran_it(repos: Repositories) {
    let config = lobby_config();
    let mut world = WorldServer::world_config(&config);
    world.inbox_limit = 1;
    let server = start_world(repos, config, &world).await;
    let control = host_commands(&server);
    server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    client.close().await;
    players_until(&server, <[PlayerView]>::is_empty).await;
    assert_eq!(server.runtime.inspect(ONE).await.unwrap().instances, 1, "warm");

    let guard = stall(&server).await;
    let advance = spawn_command(&control, "time.advance", serde_json::json!({ "ms": FIVE_MINUTES }));
    tokio::time::sleep(Duration::from_millis(50)).await;
    assert!(!advance.is_finished(), "the shard did not run the change yet");
    drop(guard);
    let answer: Value = serde_json::from_str(&advance.await.unwrap()).unwrap();
    assert!(answer["now_ms"].as_u64().unwrap() >= FIVE_MINUTES);
    assert_eq!(server.runtime.inspect(ONE).await.unwrap().instances, 0, "cold");

    server.server.account("bob", "secret").await;
    let mut bob = server.in_world("bob", "secret", 1).await.unwrap();
    bob.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    bob.send("poison").await.unwrap();
    assert!(bob.closed_within(CLOSE_WAIT).await, "the shard is poisoned");
    let Value::Object(args) = serde_json::json!({ "ms": 1 }) else {
        unreachable!()
    };
    assert!(
        matches!(
            control.call_json("time.advance", &args).await,
            Err(CallError::Command(CommandError::Refused(_)))
        ),
        "a shard that did not run the change is reported"
    );
    server.stop().await;
}

/// Council G8: a shard command's answer is sent after the shard flushed the step it ran in, so the answer never
/// overtakes the command's effect on the shard's connections. A quick command and a `hold` are queued behind a
/// `stall`: they run in one step, and the quick one's answer waits until the held step ends.
async fn a_command_answer_waits_for_its_shards_flush(repos: Repositories) {
    let server = start(repos).await;
    let guard = stall(&server).await;
    let mut quick = Box::pin(server.runtime.command(ONE, "stall", "", CommandCaller::Operator));
    assert!(
        tokio::time::timeout(Duration::from_millis(20), &mut quick)
            .await
            .is_err()
    );
    let held = Held::new();
    let mut hold = Box::pin(server.runtime.command(ONE, "hold", "", CommandCaller::Operator));
    assert!(
        tokio::time::timeout(Duration::from_millis(20), &mut hold)
            .await
            .is_err()
    );
    drop(guard);
    assert!(
        tokio::time::timeout(Duration::from_millis(100), &mut quick)
            .await
            .is_err(),
        "answered only after the step's flush"
    );
    drop(held);
    assert!(quick.await.unwrap().is_ok());
    assert!(hold.await.unwrap().is_ok());
    server.stop().await;
}

/// Council J12: `packets.inject` of a line from the client answers after the flush of the step that handled the line,
/// as a command does (G8): the inject is queued behind a `stall`, a `hold` behind it keeps the step from its flush, and
/// the answer waits until the hold ends; the line's effect is then in the client's queue.
async fn an_injected_line_is_answered_after_its_steps_flush(repos: Repositories) {
    let server = start(repos).await;
    let control = host_commands(&server);
    server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let guard = stall(&server).await;
    let inject = spawn_command(
        &control,
        "packets.inject",
        serde_json::json!({ "player": "aliceHero", "direction": "in", "line": "echo injected" }),
    );
    tokio::time::sleep(Duration::from_millis(20)).await;
    let held = Held::new();
    let mut hold = Box::pin(server.runtime.command(ONE, "hold", "", CommandCaller::Operator));
    assert!(
        tokio::time::timeout(Duration::from_millis(20), &mut hold)
            .await
            .is_err()
    );
    drop(guard);
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert!(!inject.is_finished(), "answered only after the step's flush");
    drop(held);
    let answer: Value = serde_json::from_str(&inject.await.unwrap()).unwrap();
    assert_eq!(answer["sent"], Value::Bool(true));
    assert!(hold.await.unwrap().is_ok());
    assert_eq!(client.wait_for("echo", CLOSE_WAIT).await.unwrap(), "echo injected");
    server.stop().await;
}

/// Council G14: a session whose character left the world while its final save hangs is listed by `sessions.list`
/// with its name and what the host knows of its saves, until the save is answered.
async fn a_leaving_session_is_listed_with_its_name_and_save_until_its_final_save(repos: Repositories) {
    let held = Arc::new(HeldSaves {
        inner: Arc::clone(&repos.characters),
        holding: AtomicBool::new(true),
        gate: Semaphore::new(0),
    });
    let repos = Repositories {
        accounts: Arc::clone(&repos.accounts),
        characters: Arc::clone(&held) as Arc<dyn CharacterRepository>,
        items: Arc::clone(&repos.items),
        realm: Arc::clone(&repos.realm),
    };
    let mut config = lobby_config();
    config.timeouts.leave = Duration::from_secs(20);
    let server = start_with(repos, config).await;
    let control = host_commands(&server);
    let sessions = || async {
        let answer = control
            .call_json("sessions.list", &serde_json::Map::new())
            .await
            .unwrap();
        serde_json::from_str::<Vec<Value>>(&answer).unwrap()
    };
    server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    client.close().await;
    players_until(&server, <[PlayerView]>::is_empty).await;

    let listed = sessions().await;
    let [leaving] = listed.as_slice() else {
        panic!("{listed:?}")
    };
    assert_eq!(leaving["state"], "leaving");
    assert_eq!(leaving["name"], "aliceHero");
    assert_eq!(leaving["final_save"], 1);
    assert_eq!(
        leaving["save"],
        serde_json::json!({ "version": 1, "confirmed": 0, "dirty": false })
    );

    held.holding.store(false, Ordering::Release);
    held.gate.add_permits(1);
    let deadline = Instant::now() + CLOSE_WAIT;
    while !sessions().await.is_empty() {
        assert!(Instant::now() < deadline, "the session ends with its final save");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    server.stop().await;
}

/// Council E3: the old session's exit is still in the shard's inbox (the thread is busy) when the lobby's wait for
/// it lapses and the account enters again, while the inbox is full. The entry is refused before it takes anything:
/// the old session is not superseded and its final save is written (version 1), not dropped for an entry that never
/// happened.
async fn an_entry_refused_by_a_full_inbox_takes_nothing_from_the_older_session(repos: Repositories) {
    let mut config = lobby_config();
    config.timeouts.leave = Duration::from_secs(1);
    let mut world = WorldServer::world_config(&config);
    world.inbox_limit = 2;
    let server = start_world(repos.clone(), config, &world).await;
    let account = server.server.account("alice", "secret").await;
    let mut old = server.in_world("alice", "secret", 1).await.unwrap();
    old.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let player = players_until(&server, |p| p.len() == 1).await.remove(0);
    assert!(player.save.dirty, "a new character: its final save writes version 1");

    let guard = stall(&server).await;
    let mut queued = Vec::new();
    for _ in 0..2 {
        let mut inspect = Box::pin(server.runtime.inspect(ONE));
        assert!(
            tokio::time::timeout(Duration::from_millis(20), &mut inspect)
                .await
                .is_err()
        );
        queued.push(inspect);
    }
    old.close().await;
    // The login waits out the leave bound, then the entry meets the full inbox.
    let mut new = server.in_world("alice", "secret", 1).await.unwrap();
    assert!(new.closed_within(CLOSE_WAIT).await, "refused while the inbox is full");
    drop(guard);
    for inspect in queued {
        inspect.await.unwrap();
    }
    let saved = stored_until(&repos, account, 1).await;
    assert_eq!(
        (saved.save_version, stored_position(&saved)),
        (1, position(&player)),
        "the old session's final save is written"
    );
    server.stop().await;
}

/// Review of PR #5: the old session's exit is still in its shard's inbox (the thread is busy past the lobby's wait
/// for it) when the account enters again on a channel of another shard. The old session's final state exists only
/// on the busy shard, so the entry is refused rather than taking the character over with the older row; once the
/// busy shard handles the exit, its final save is written and the next login enters with it.
async fn an_entry_on_another_shard_waits_for_a_busy_shard_to_handle_the_older_exit(repos: Repositories) {
    let mut config = lobby_config();
    config.timeouts.leave = Duration::from_secs(1);
    let server = start_with(repos.clone(), config).await;
    let account = server.server.account("alice", "secret").await;
    let mut old = server.in_world("alice", "secret", 1).await.unwrap();
    old.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let player = players_until(&server, |p| p.len() == 1).await.remove(0);
    assert!(player.save.dirty, "a new character: only its final save stores it");

    let guard = stall(&server).await;
    old.close().await;
    // The login waits out the leave bound; channel 1's shard still holds the character.
    let mut refused = server.in_world("alice", "secret", 2).await.unwrap();
    assert!(
        refused.closed_within(CLOSE_WAIT).await,
        "refused while the old exit waits"
    );
    drop(guard);
    let saved = stored_until(&repos, account, 1).await;
    assert_eq!(
        (saved.save_version, stored_position(&saved)),
        (1, position(&player)),
        "the old session's final save is written"
    );

    let mut new = server.in_world("alice", "secret", 2).await.unwrap();
    new.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    // Entered on channel 2's shard.
    let entered = server.runtime.inspect(TWO).await.unwrap().players.remove(0);
    assert_eq!(
        (entered.save.version, entered.save.dirty, position(&entered)),
        (1, false, position(&player)),
        "it enters as the final save stored it"
    );
    new.close().await;
    server.stop().await;
}

/// The same on the busy shard's own channel: the entry waits in the inbox behind the old session's exit, which the
/// shard handles first, so the new session enters with the old session's final state (written, or handed over while
/// it is written), never with the older row.
async fn an_entry_on_the_busy_shard_follows_the_older_exit(repos: Repositories) {
    let mut config = lobby_config();
    config.timeouts.leave = Duration::from_secs(1);
    let server = start_with(repos.clone(), config).await;
    server.server.account("alice", "secret").await;
    let mut old = server.in_world("alice", "secret", 1).await.unwrap();
    old.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let player = players_until(&server, |p| p.len() == 1).await.remove(0);

    let guard = stall(&server).await;
    old.close().await;
    let release = tokio::spawn(async move {
        // Past the leave bound, with the entry queued behind the exit.
        tokio::time::sleep(Duration::from_millis(1500)).await;
        drop(guard);
    });
    let new = server.in_world("alice", "secret", 1).await;
    release.await.unwrap();
    let mut new = new.unwrap();
    new.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let entered = players_until(&server, |p| p.len() == 1).await.remove(0);
    assert_ne!(entered.session, player.session);
    assert_eq!(
        position(&entered),
        position(&player),
        "it enters as the old session left it"
    );
    new.close().await;
    server.stop().await;
}

/// Council E5: the world disconnects a session after a last notice; before the step's flush puts the notice in the
/// output queue, the client's keep-alive reaches the lobby. The lobby must not see the world's end yet (it would end
/// the connection and lose the notice): both queues close after the flush.
async fn a_keep_alive_before_the_flush_does_not_lose_the_last_notice(repos: Repositories) {
    let server = start(repos).await;
    server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let held = Held::new();
    let stalled = stall(&server).await;
    // Behind the stall: `bye` (the notice and the disconnect), then `hold`, which keeps the step from its flush.
    client.send("bye").await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let mut hold = Box::pin(server.runtime.command(ONE, "hold", "", CommandCaller::Operator));
    assert!(
        tokio::time::timeout(Duration::from_millis(20), &mut hold)
            .await
            .is_err()
    );
    drop(stalled);
    // The thread handled `bye` and waits in `hold`, before the flush. A keep-alive comes in meanwhile.
    tokio::time::sleep(Duration::from_millis(100)).await;
    client.send("0").await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop(held);
    hold.await.unwrap().unwrap();
    assert_eq!(client.wait_for("bye", CLOSE_WAIT).await.unwrap(), "bye");
    assert!(client.closed_within(CLOSE_WAIT).await);
    server.stop().await;
}

/// runtime.md §6: the stop reaches the shard ahead of an entry the gate already let through (it saw the shard
/// running). The shard no longer takes characters: the entry is refused at once, its connection ends and its exit
/// completes, instead of a session left open with nothing to ever save or remove it.
async fn an_entry_overtaken_by_the_stop_is_refused_and_let_go(repos: Repositories) {
    let server = start(repos).await;
    server.server.account("alice", "secret").await;
    let granted = server.server.login("alice", "secret").await.unwrap().granted().unwrap();
    let (mut client, list) = server.server.enter_with(&granted, "alice", "secret", 1).await.unwrap();
    if list.is_empty() {
        client.send("Char_NEW aliceHero 0 0 0 0").await.unwrap();
        client.character_list().await.unwrap();
    }
    let guard = stall(&server).await;
    let WorldServer { server: lobby, runtime } = server;
    let mut stopping = Box::pin(runtime.shutdown(Instant::now() + Duration::from_secs(10)));
    assert!(
        tokio::time::timeout(Duration::from_millis(50), &mut stopping)
            .await
            .is_err(),
        "the stop is queued"
    );
    client.enter_world(0).await.unwrap();
    // The lobby hands the character over: the entry is queued behind the stop.
    tokio::time::sleep(Duration::from_millis(300)).await;
    drop(guard);
    assert!(
        client.closed_within(Duration::from_secs(5)).await,
        "refused at once, before the threads end"
    );
    let stopped = stopping.await;
    assert_eq!((stopped.shards_late, stopped.threads_stuck), (0, 0), "{stopped:?}");
    lobby.stop().await;
}

/// saves.md §6: an engine panic poisons its shard. Its sessions end at once, their exits complete (the account signs
/// in again without waiting for the leave bound), the shard's channel refuses new entries, and the stop counts it
/// as stopped.
async fn a_poisoned_shard_ends_its_sessions_and_refuses_new_ones(repos: Repositories) {
    let mut config = lobby_config();
    config.timeouts.leave = Duration::from_secs(20);
    let server = start_with(repos, config).await;
    server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    client.send("poison").await.unwrap();
    assert!(client.closed_within(CLOSE_WAIT).await, "the session ends");

    let started = Instant::now();
    let granted = server.server.login("alice", "secret").await.unwrap().granted().unwrap();
    assert!(
        started.elapsed() < Duration::from_secs(10),
        "the exit completed: no wait for the leave bound"
    );
    let (mut again, _) = server.server.enter_with(&granted, "alice", "secret", 1).await.unwrap();
    again.enter_world(0).await.unwrap();
    assert!(
        again.closed_within(CLOSE_WAIT).await,
        "the poisoned shard refuses the character"
    );
    assert!(matches!(
        server.runtime.inspect(ONE).await,
        Err(RuntimeError::ShardGone)
    ));

    let (_, world) = server.stop().await;
    assert_eq!((world.shards_late, world.threads_stuck), (0, 0), "{world:?}");
}

/// saves.md §5 (open question 3, settled): a takeover is committed only when the shard takes the entry. alice's old
/// session on channel 2 leaves while a periodic save is still being written, so its final save waits behind it; she
/// signs in again on channel 1, whose shard a message queued ahead of her entry poisons. The entry is refused there
/// and took nothing over: the old session's final save is still written.
async fn a_takeover_refused_by_a_shard_that_poisons_leaves_the_older_save_alone(repos: Repositories) {
    let held = Arc::new(HeldSaves {
        inner: Arc::clone(&repos.characters),
        holding: AtomicBool::new(false),
        gate: Semaphore::new(0),
    });
    let repos = Repositories {
        accounts: Arc::clone(&repos.accounts),
        characters: Arc::clone(&held) as Arc<dyn CharacterRepository>,
        items: Arc::clone(&repos.items),
        realm: Arc::clone(&repos.realm),
    };
    let mut config = lobby_config();
    config.timeouts.leave = Duration::from_secs(1);
    let server = start_with(repos.clone(), config).await;
    let account = server.server.account("alice", "secret").await;
    server.server.account("bob", "secret").await;
    let mut bob = server.in_world("bob", "secret", 1).await.unwrap();
    bob.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let mut old = server.in_world("alice", "secret", 2).await.unwrap();
    old.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let on_two = |check: fn(&[PlayerView]) -> bool| {
        let server = &server;
        async move {
            let deadline = Instant::now() + CLOSE_WAIT;
            loop {
                let players = server.runtime.inspect(TWO).await.unwrap().players;
                if check(&players) {
                    return players;
                }
                assert!(Instant::now() < deadline, "{players:?}");
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        }
    };

    // The periodic save (version 1) hangs; a step makes alice dirty again, so her final save (version 2) waits.
    held.holding.store(true, Ordering::Release);
    server.runtime.advance_clock(FIVE_MINUTES).unwrap();
    on_two(|p| p.first().is_some_and(|p| !p.save.dirty)).await;
    old.send("nudge").await.unwrap();
    let moved = on_two(|p| p.first().is_some_and(|p| p.save.dirty)).await.remove(0);
    old.close().await;
    on_two(<[PlayerView]>::is_empty).await;

    // Channel 1's shard stalls with bob's `poison` behind the stall; alice's new entry (after the leave bound) queues
    // behind the poison.
    let guard = stall(&server).await;
    bob.send("poison").await.unwrap();
    tokio::time::sleep(Duration::from_millis(50)).await;
    let mut new = server.in_world("alice", "secret", 1).await.unwrap();
    tokio::time::sleep(Duration::from_millis(100)).await;
    drop(guard);
    assert!(
        new.closed_within(CLOSE_WAIT).await,
        "the poisoned shard refuses the entry"
    );

    held.holding.store(false, Ordering::Release);
    held.gate.add_permits(8);
    let saved = stored_until(&repos, account, 2).await;
    assert_eq!(
        (saved.save_version, stored_position(&saved)),
        (2, position(&moved)),
        "the old session's final save was not taken over"
    );
    server.stop().await;
}

/// Council K11: `metrics` runs inside a step, so it reports the shard's counters as of the end of the last completed
/// step, the boundary its step times have: a packet handled earlier in the same step is not counted yet (its step's
/// time is not either), and the next `metrics` counts both.
async fn metrics_report_the_counters_of_the_last_completed_step(repos: Repositories) {
    let server = start(repos).await;
    let mut commands = control::CommandsBuilder::new(control::Mode::Development);
    server.runtime.register_commands(&mut commands);
    let control = Arc::new(control::Control::new(
        commands.build().unwrap(),
        server.runtime.dispatch(),
    ));
    let metrics = |control: Arc<control::Control>| async move {
        let answer = control.call_json("metrics", &serde_json::Map::new()).await.unwrap();
        let answer: serde_json::Value = serde_json::from_str(&answer).unwrap();
        answer["shards"][0].clone()
    };
    server.server.account("alice", "secret").await;
    let mut alice = server.in_world("alice", "secret", 1).await.unwrap();
    alice.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let before = metrics(Arc::clone(&control)).await;
    assert_eq!(before["unknown_packets"], serde_json::json!(0), "{before}");

    // The shard's thread waits inside a step; a packet, then `metrics`, queue behind it and run in that same step.
    let guard = stall(&server).await;
    alice.send("nothing_handles_this 1").await.unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let during = tokio::spawn(metrics(Arc::clone(&control)));
    tokio::time::sleep(Duration::from_millis(200)).await;
    drop(guard);
    let during = during.await.unwrap();
    assert_eq!(
        during["unknown_packets"],
        serde_json::json!(0),
        "the step that handled the packet had not ended: {during}"
    );
    let after = metrics(Arc::clone(&control)).await;
    assert_eq!(after["unknown_packets"], serde_json::json!(1), "{after}");
    assert!(
        after["steps"]["count"].as_u64().unwrap() > during["steps"]["count"].as_u64().unwrap(),
        "with the step's time: {during} then {after}"
    );
    server.stop().await;
}

/// The runtime's gate, but the exits it is told of wait in `held` while `holding` is set: the world does not hear
/// that a connection ended, so its session stays in the world.
struct HoldingGate {
    inner: Arc<dyn lobby::WorldGate>,
    holding: AtomicBool,
    held: Mutex<Vec<(lobby::WorldExit, lobby::ExitCompletion)>>,
}

impl lobby::WorldGate for HoldingGate {
    fn enter(&self, entry: lobby::WorldEntry) -> Result<lobby::WorldLink, lobby::WorldRefused> {
        self.inner.enter(entry)
    }

    fn leave(&self, exit: lobby::WorldExit, done: lobby::ExitCompletion) {
        if self.holding.load(Ordering::Acquire) {
            self.held.lock().unwrap().push((exit, done));
        } else {
            self.inner.leave(exit, done);
        }
    }
}

/// Council B R12: a new entry takes a character whose older session is still in the world on the same shard (its exit
/// never reached the world), and the older session's exit panics the engine. The shard is poisoned: the new entry is
/// refused (its connection ends, its claim on the character is given back) instead of a session kept with open queues
/// on a shard that no longer runs anything.
async fn an_entry_whose_takeover_poisons_the_shard_is_refused(repos: Repositories) {
    let mut config = lobby_config();
    config.timeouts.leave = Duration::from_secs(1);
    let world = WorldServer::world_config(&config);
    let runtime = runtime::Runtime::start(
        &world,
        testkit::harness::synthetic_content(),
        registry(),
        &repos,
        tokio::runtime::Handle::current(),
    )
    .await
    .unwrap();
    let gate = Arc::new(HoldingGate {
        inner: runtime.gate(),
        holding: AtomicBool::new(false),
        held: Mutex::new(Vec::new()),
    });
    let channels: Vec<ChannelId> = config.channels.iter().map(|channel| channel.id).collect();
    let lobby = testkit::harness::TestServer::start_with_world(config, repos, Some(Arc::clone(&gate) as _))
        .await
        .unwrap();
    runtime.publish_channels(
        channels
            .into_iter()
            .filter_map(|channel| Some((channel, lobby.lobby.channel_addr(channel)?))),
    );
    let server = WorldServer { server: lobby, runtime };
    server.server.account("alice", "secret").await;
    let mut old = server.in_world("alice", "secret", 1).await.unwrap();
    old.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    players_until(&server, |p| p.len() == 1).await;

    // The old connection ends, but the world does not hear it: the session stays in the world.
    gate.holding.store(true, Ordering::Release);
    old.close().await;
    POISON_ON_LEAVE.store(true, Ordering::Release);
    let mut new = server.in_world("alice", "secret", 1).await.unwrap();
    assert!(
        new.closed_within(CLOSE_WAIT).await,
        "the poisoned shard refuses the entry"
    );
    let shard = server.runtime.inspect(ONE).await;
    assert!(shard.is_err(), "the shard is poisoned: {shard:?}");

    POISON_ON_LEAVE.store(false, Ordering::Release);
    gate.holding.store(false, Ordering::Release);
    for (exit, done) in gate.held.lock().unwrap().drain(..) {
        gate.inner.leave(exit, done);
    }
    server.stop().await;
}

/// D141: a durable action's answer is held while its save hangs, and reaches the client once the save is stored.
async fn a_held_answer_shows_once_its_save_is_stored(repos: Repositories) {
    let held = Arc::new(HeldSaves {
        inner: Arc::clone(&repos.characters),
        holding: AtomicBool::new(false),
        gate: Semaphore::new(0),
    });
    let repos = Repositories {
        accounts: Arc::clone(&repos.accounts),
        characters: Arc::clone(&held) as Arc<dyn CharacterRepository>,
        items: Arc::clone(&repos.items),
        realm: Arc::clone(&repos.realm),
    };
    let server = start(repos.clone()).await;
    let account = server.server.account("alice", "secret").await;
    let mut client = server.in_world("alice", "secret", 1).await.unwrap();
    client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    held.holding.store(true, Ordering::Release);
    client.send("attempt 5").await.unwrap();
    client.send("attempt 7").await.unwrap();
    assert_eq!(
        client.wait_for("echo", CLOSE_WAIT).await.unwrap(),
        "echo busy",
        "busy while it is held"
    );
    assert!(
        client.wait_for("echo", Duration::from_millis(300)).await.is_err(),
        "nothing shown while its save hangs"
    );
    held.holding.store(false, Ordering::Release);
    held.gate.add_permits(1);
    assert_eq!(client.wait_for("echo", CLOSE_WAIT).await.unwrap(), "echo held 5");
    let stored = stored_until(&repos, account, 1).await;
    assert_eq!(stored.stats.gold, 5);
    let report = persistence::audit(&repos.items.audit(stored.name.as_str()).await.unwrap().unwrap());
    assert!(report.is_clean(), "{}", report.to_json());
    client.close().await;
    server.stop().await;
}

/// D141 §5, §7: the account signs in again while the attempt's save and the final save hang. The new session takes
/// the character over with the newest state (the attempt's outcome) and never gets the old session's held answer; its
/// own save stores the outcome and its gold event once.
async fn a_takeover_drops_a_held_answer_and_enters_with_its_outcome(repos: Repositories) {
    let held = Arc::new(HeldSaves {
        inner: Arc::clone(&repos.characters),
        holding: AtomicBool::new(false),
        gate: Semaphore::new(0),
    });
    let repos = Repositories {
        accounts: Arc::clone(&repos.accounts),
        characters: Arc::clone(&held) as Arc<dyn CharacterRepository>,
        items: Arc::clone(&repos.items),
        realm: Arc::clone(&repos.realm),
    };
    let mut config = lobby_config();
    config.timeouts.leave = Duration::from_secs(1);
    let server = start_with(repos.clone(), config).await;
    let account = server.server.account("alice", "secret").await;
    let mut old = server.in_world("alice", "secret", 1).await.unwrap();
    old.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    held.holding.store(true, Ordering::Release);
    old.send("attempt 5").await.unwrap();
    // The attempt's save hangs; the old connection ends: its final save waits behind it.
    players_until(&server, |p| p.first().is_some_and(|p| p.save.sent > 0)).await;
    old.close().await;
    players_until(&server, <[PlayerView]>::is_empty).await;

    let mut new = server.in_world("alice", "secret", 1).await.unwrap();
    new.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    assert!(
        new.wait_for("echo", Duration::from_millis(300)).await.is_err(),
        "the old session's held answer never reaches the new one"
    );
    let player = players_until(&server, |p| p.len() == 1).await.remove(0);
    assert!(player.save.dirty, "it saves the state it was handed itself");

    // The database comes back: whatever lands, the newest state stays, with the attempt's gold and its event once.
    held.holding.store(false, Ordering::Release);
    held.gate.add_permits(8);
    server.runtime.advance_clock(FIVE_MINUTES).unwrap();
    let saved = stored_until(&repos, account, player.save.version + 1).await;
    assert_eq!(saved.stats.gold, 5, "the attempt's outcome is stored");
    let data = repos.items.audit(saved.name.as_str()).await.unwrap().unwrap();
    assert_eq!(data.gold_events.len(), 1, "its gold event is stored once");
    assert!(persistence::audit(&data).is_clean());
    assert!(
        new.wait_for("echo", Duration::from_millis(200)).await.is_err(),
        "still nothing for the new session"
    );
    new.close().await;
    server.stop().await;
}
