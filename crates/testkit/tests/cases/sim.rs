//! The simulator: the synthetic content, a probe system speaking stand-in packets (the real ones come with task
//! 2.3), fake clients through the real codec, virtual time, saves, and the run-twice check.

use content::{CellPos, Content};
use game_api::{
    Ctx, DisconnectReason, Event, EventKind, MapJoinSlot, PacketError, Registrar, RegistryBuilder, Request,
};
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId};
use proto::Region;
use shard::CharacterRecord;
use std::cell::Cell;
use std::path::Path;
use std::sync::Arc;
use testkit::sim::{Direction, HostEvent, Login, RunTwiceError, SimConfig, Simulator, run_twice};
use world::{Audience, PlayerKey, Role, SessionId};

const TOWN: MapId = MapId::new(1);
const FIELD: MapId = MapId::new(2);
const CH1: ChannelId = ChannelId::new(1);
const CH2: ChannelId = ChannelId::new(2);

fn content() -> Arc<Content> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content");
    Arc::new(content::load(&root).unwrap())
}

fn id(ctx: &Ctx<'_>, player: PlayerKey) -> u64 {
    ctx.player(player).map_or(0, |p| p.character().get())
}

/// Stand-ins for the systems of Phase 2, small enough to read at a glance.
fn probe(r: &mut Registrar<'_>) {
    r.map_join(MapJoinSlot::At, |ctx, player| {
        let at = ctx.player(player).and_then(|p| p.location()).unwrap();
        ctx.send_text(player, &format!("at {} {} {}", at.map.get(), at.cell.x, at.cell.y));
    });
    r.on(EventKind::JoinedMap, |ctx, event| {
        let Event::JoinedMap { player } = *event else { return };
        let instance = ctx.player(player).and_then(|p| p.instance()).unwrap();
        let me = id(ctx, player);
        ctx.broadcast_text(Audience::MapExcept(instance, player), &format!("in {me}"));
        let others: Vec<u64> = ctx
            .world()
            .instance(instance)
            .unwrap()
            .players()
            .iter()
            .filter(|&&p| p != player)
            .map(|&p| id(ctx, p))
            .collect();
        for other in others {
            ctx.send_text(player, &format!("in {other}"));
        }
    });
    r.on(EventKind::LeftMap, |ctx, event| {
        let Event::LeftMap { player, from } = *event else {
            return;
        };
        let me = id(ctx, player);
        ctx.broadcast_text(Audience::Map(from.instance), &format!("out {me}"));
    });
    r.packet("walk", walk);
    // `jointsave <n>`: one joint save of the player and character `n` (D156), nothing held.
    r.packet("jointsave", |ctx, player, line| {
        let other = line
            .split(' ')
            .nth(1)
            .and_then(|w| w.parse().ok())
            .and_then(|n| ctx.world().player_by_character(CharacterId::new(n)))
            .ok_or(PacketError::NotNow)?;
        ctx.save_joint(player, other);
        Ok(())
    });
    // `reserve <key>`: a realm probe operation; once reserved, the player is saved with it (`SaveWith`).
    r.packet("reserve", |ctx, player, line| {
        let key = line
            .split(' ')
            .nth(1)
            .and_then(|w| w.parse().ok())
            .ok_or(PacketError::NotNow)?;
        let character = ctx
            .player(player)
            .map(game_api::Player::character)
            .ok_or(PacketError::NotNow)?;
        ctx.realm(game_api::realm::RealmRequest::Reserve {
            character,
            op: game_api::realm::RealmOp::Probe {
                key,
                write: game_api::realm::RealmWrite::None,
            },
        });
        Ok(())
    });
    r.realm_answer(game_api::realm::RealmAnswerKind::Probe, |ctx, answer| {
        if let game_api::realm::RealmAnswer::Reserved { character, op_id, op } = answer
            && let Some(player) = ctx.world().player_by_character(*character)
        {
            ctx.save_with(player, *op_id, op.write().clone());
        }
    });
    r.packet("say", |ctx, player, line| {
        let instance = ctx
            .player(player)
            .and_then(|p| p.instance())
            .ok_or(PacketError::NotNow)?;
        let text = line.split_once(' ').map_or("", |(_, text)| text);
        let me = id(ctx, player);
        ctx.broadcast_text(Audience::MapExcept(instance, player), &format!("say {me} {text}"));
        Ok(())
    });
    r.packet("go", |ctx, player, line| {
        let map = line
            .split(' ')
            .nth(1)
            .and_then(|w| w.parse().ok())
            .ok_or(PacketError::NotNow)?;
        ctx.request(Request::ChangeMap {
            player,
            map: MapId::new(map),
            cell: None,
        });
        Ok(())
    });
    // `spin <n>`: a timer that schedules itself at no delay `n` times more (`max`: for ever), work a step's timer
    // budget leaves due.
    r.packet("spin", |ctx, _, line| {
        let times = match line.split(' ').nth(1) {
            Some("max") => u64::MAX,
            word => word.and_then(|w| w.parse().ok()).ok_or(PacketError::NotNow)?,
        };
        ctx.schedule(0, spin_timer(times));
        Ok(())
    });
    r.packet("kick", |ctx, player, _| {
        ctx.request(Request::Disconnect {
            player,
            reason: DisconnectReason::Kicked,
        });
        Ok(())
    });
}

fn spin_timer(times: u64) -> game_api::SystemTimer {
    game_api::SystemTimer {
        handler: |ctx, _, left| {
            if left > 0 {
                ctx.schedule(0, spin_timer(left - 1));
            }
        },
        target: game_api::TimerTarget::Shard,
        data: times,
    }
}

fn walk(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let mut words = line.split(' ').skip(1).filter_map(|w| w.parse::<u16>().ok());
    let (Some(x), Some(y)) = (words.next(), words.next()) else {
        return Err(PacketError::NotNow);
    };
    let to = CellPos::new(x, y);
    let at = ctx
        .player(player)
        .and_then(|p| p.location())
        .ok_or(PacketError::NotNow)?;
    ctx.move_player(player, to).map_err(|_| PacketError::NotNow)?;
    let me = id(ctx, player);
    ctx.broadcast_text(Audience::MapExcept(at.instance, player), &format!("mv {me} {x} {y}"));
    Ok(())
}

fn simulator(config: SimConfig) -> Simulator {
    let mut builder = RegistryBuilder::new();
    builder.add("probe", probe);
    let mut sim = Simulator::new(content(), Arc::new(builder.build().unwrap()), &config);
    for n in 1..=4 {
        sim.store_mut()
            .insert(character(n, TOWN, CellPos::new(10 + u16::try_from(n).unwrap(), 6)));
    }
    sim
}

fn character(n: u64, map: MapId, cell: CellPos) -> CharacterRecord {
    CharacterRecord {
        id: CharacterId::new(n),
        name: format!("Hero{n}").into(),
        class: Class::Swordsman,
        gender: Gender::Male,
        hair_style: HairStyle::new(0),
        hair_color: HairColor::new(0),
        level: 1,
        job_level: 1,
        hero_level: 0,
        hp: 221,
        mp: 60,
        map,
        cell,
        items: Default::default(),
        progress: Default::default(),
        save_version: 1,
    }
}

fn login(n: u64, channel: ChannelId, region: Region) -> Login {
    Login {
        account: AccountId::new(n),
        role: Role::Player,
        character: CharacterId::new(n),
        channel,
        region,
    }
}

fn owned(lines: &[&str]) -> Vec<String> {
    lines.iter().map(|&l| l.to_owned()).collect()
}

#[test]
fn two_clients_see_each_other_walk_talk_and_leave_through_the_real_codec() {
    let mut sim = simulator(SimConfig::default());
    let a = sim.enter(login(1, CH1, Region::Polish)).unwrap();
    let b = sim.enter(login(2, CH1, Region::German)).unwrap();
    assert_eq!(sim.received(a).unwrap(), owned(&["at 1 11 6", "in 2"]));
    assert_eq!(sim.received(b).unwrap(), owned(&["at 1 12 6", "in 1"]));

    // Text outside ASCII crosses both codecs in the clients' codepages (Windows-1250 for both).
    sim.send(a, &["walk 13 7", "say zażółć gęślą jaźń"]).unwrap();
    assert_eq!(
        sim.received(b).unwrap(),
        owned(&["mv 1 13 7", "say 1 zażółć gęślą jaźń"])
    );
    assert!(sim.received(a).unwrap().is_empty());

    sim.disconnect(a).unwrap();
    assert_eq!(sim.received(b).unwrap(), owned(&["out 1"]));
    assert!(sim.is_closed(a));
    assert_eq!(
        sim.transcript().of(a),
        owned(&[
            "< at 1 11 6",
            "< in 2",
            "> walk 13 7",
            "> say zażółć gęślą jaźń",
            "x client left"
        ])
    );
}

#[test]
fn channels_on_different_shards_never_see_each_other() {
    let config = SimConfig {
        channels: vec![CH1, CH2],
        shards: 2,
        ..SimConfig::default()
    };
    let mut sim = simulator(config);
    let a = sim.enter(login(1, CH1, Region::English)).unwrap();
    let b = sim.enter(login(2, CH2, Region::English)).unwrap();
    let c = sim.enter(login(3, CH2, Region::English)).unwrap();
    assert_eq!(sim.received(a).unwrap(), owned(&["at 1 11 6"]));
    assert_eq!(sim.received(c).unwrap(), owned(&["at 1 13 6", "in 2"]));
    assert_eq!(sim.received(b).unwrap(), owned(&["at 1 12 6", "in 3"]));
    assert_eq!(sim.shard(0).unwrap().world().player_count(), 1);
    assert_eq!(sim.shard_of(CH2).unwrap().world().player_count(), 2);
}

#[test]
fn virtual_time_lets_maps_idle_out_in_no_time() {
    let mut sim = simulator(SimConfig::default());
    let a = sim.enter(login(1, CH1, Region::English)).unwrap();
    sim.send(a, &["go 2"]).unwrap();
    let world = sim.shard(0).unwrap().world();
    assert_eq!(world.instance_count(), 2, "the town is warm, the field active");
    sim.advance(299_999).unwrap();
    assert_eq!(sim.shard(0).unwrap().world().instance_count(), 2);
    sim.advance(1).unwrap();
    assert_eq!(sim.shard(0).unwrap().world().instance_count(), 1);
    assert_eq!(sim.now().as_millis(), 300_000);
}

/// `jump` moves the clock as a live server's `time.advance` does: a recurring timer (the periodic save) runs once
/// however many intervals passed, at the new time, where `advance` stops at each of its deadlines.
#[test]
fn a_jump_runs_what_became_due_once_at_the_new_time() {
    let timers = |sim: &Simulator| sim.shard(0).unwrap().stats().timers;
    let mut stepped = simulator(SimConfig::default());
    stepped.enter(login(1, CH1, Region::English)).unwrap();
    let mut jumped = simulator(SimConfig::default());
    jumped.enter(login(1, CH1, Region::English)).unwrap();
    let before = timers(&jumped);
    stepped.advance(1_000_000).unwrap();
    jumped.jump(1_000_000).unwrap();
    assert_eq!(timers(&jumped) - before, 1, "the periodic save, once");
    assert!(
        timers(&stepped) - before >= 3,
        "at each interval: {}",
        timers(&stepped) - before
    );
    assert_eq!(jumped.now(), stepped.now());
    // The next one is an interval after the jump.
    let after = timers(&jumped);
    jumped.jump(299_999).unwrap();
    assert_eq!(timers(&jumped), after);
    jumped.jump(1).unwrap();
    assert_eq!(timers(&jumped), after + 1);
}

/// A jump drains what became due before it returns, as a live shard drains a clock change before it answers it:
/// work beyond one step's timer budget runs too; work that never ends is `Unsettled` after the drain's batches, and
/// the clock moved all the same (`docs/spec/world/saves.md` §2, council L5).
#[test]
fn a_jump_settles_or_says_it_did_not() {
    let timers = |sim: &Simulator| sim.shard(0).unwrap().stats().timers;
    let mut sim = simulator(SimConfig::default());
    let a = sim.enter(login(1, CH1, Region::English)).unwrap();
    // Three budgets' worth: more than one step runs.
    let start = timers(&sim);
    sim.send(a, &["spin 12000"]).unwrap();
    sim.jump(1).unwrap();
    assert!(timers(&sim) - start > 12_000, "{}", timers(&sim) - start);
    let before = timers(&sim);
    sim.jump(0).unwrap();
    assert_eq!(timers(&sim), before, "nothing was left due");

    sim.send(a, &["spin max"]).unwrap();
    let at = sim.now();
    assert_eq!(sim.jump(10), Err(testkit::sim::SimError::Unsettled));
    assert_eq!(sim.now(), at.plus_millis(10));
}

#[test]
fn saves_reach_the_store_and_a_restarted_world_puts_the_character_back() {
    let mut sim = simulator(SimConfig::default());
    let a = sim.enter(login(1, CH1, Region::English)).unwrap();
    sim.send(a, &["go 2", "walk 5 5"]).unwrap();
    let after_portal = sim.store().get(CharacterId::new(1)).unwrap().save_version;
    assert_eq!(after_portal, 2, "the map change saved");
    sim.advance(300_000).unwrap();
    assert_eq!(
        sim.store().position(CharacterId::new(1)),
        Some((FIELD, CellPos::new(5, 5))),
        "periodic save"
    );
    sim.send(a, &["walk 6 6"]).unwrap();
    sim.shutdown().unwrap();
    assert_eq!(
        sim.store().position(CharacterId::new(1)),
        Some((FIELD, CellPos::new(6, 6))),
        "final save"
    );
    assert!(
        sim.events().iter().any(|e| matches!(
            e,
            HostEvent::Left {
                final_save: Some(4),
                ..
            }
        )),
        "{:?}",
        sim.events()
    );

    // A new world on the same store.
    let store = sim.store().clone();
    let mut restarted = simulator(SimConfig::default());
    *restarted.store_mut() = store;
    let again = restarted.enter(login(1, CH1, Region::English)).unwrap();
    assert_eq!(restarted.received(again).unwrap(), owned(&["at 2 6 6"]));
}

#[test]
fn a_world_disconnect_closes_the_client_and_comes_back_as_an_exit() {
    let mut sim = simulator(SimConfig::default());
    let a = sim.enter(login(1, CH1, Region::English)).unwrap();
    let b = sim.enter(login(2, CH1, Region::English)).unwrap();
    sim.received(b).unwrap();
    sim.send(a, &["kick"]).unwrap();
    assert!(sim.is_closed(a));
    assert_eq!(sim.received(b).unwrap(), owned(&["out 1"]));
    assert_eq!(sim.shard(0).unwrap().world().player_count(), 1);
    assert!(sim.send(a, &["walk 1 1"]).is_err());
    let closed = sim
        .transcript()
        .entries()
        .iter()
        .filter(|e| e.what == Direction::Closed)
        .count();
    assert_eq!(closed, 1);
}

/// Council E10: a line the server's codec refuses (no packet end within its limit) ends the connection, as on the wire;
/// the lines of the batch accepted before it still reach the world, and the connection's end comes back as an exit.
#[test]
fn a_codec_error_dispatches_the_accepted_lines_then_closes_the_client() {
    let mut sim = simulator(SimConfig::default());
    let a = sim.enter(login(1, CH1, Region::English)).unwrap();
    let b = sim.enter(login(2, CH1, Region::English)).unwrap();
    sim.received(b).unwrap();
    let endless = "say ".to_owned() + &"x".repeat(proto::channel::DEFAULT_LIMIT * 2);
    let sent = sim.send(a, &["say before", &endless]);
    assert!(matches!(sent, Err(testkit::sim::SimError::Codec(_))), "{sent:?}");
    assert_eq!(sim.received(b).unwrap(), owned(&["say 1 before", "out 1"]));
    assert!(sim.is_closed(a));
    assert_eq!(sim.shard(0).unwrap().world().player_count(), 1);
    // The next client's lines are not held back by a stranded batch.
    sim.send(b, &["say after"]).unwrap();
    assert!(sim.send(a, &["say again"]).is_err());
}

/// A scenario with random cells (portal to a random cell), saves and time.
fn scenario(sim: &mut Simulator) -> Result<(), testkit::sim::SimError> {
    let a = sim.enter(login(1, CH1, Region::English))?;
    let b = sim.enter(login(2, CH1, Region::Russian))?;
    sim.send(a, &["go 4", "say привет"])?;
    sim.send(b, &["go 4", "say привет"])?;
    sim.advance(600_000)?;
    sim.send(a, &["go 1", "walk 3 3"])?;
    sim.disconnect(b)?;
    sim.shutdown()
}

#[test]
fn the_same_scenario_twice_gives_the_same_transcript() {
    let transcript = run_twice(
        || {
            simulator(SimConfig {
                seed: 99,
                ..SimConfig::default()
            })
        },
        scenario,
    )
    .unwrap();
    let text = transcript.render();
    // Each recipient gets the text in its own codepage: Cyrillic has no Windows-1252 form.
    assert!(text.contains("#1 < say 2 ??????"), "{text}");
    assert!(text.lines().count() > 8, "{text}");
}

#[test]
fn a_run_that_depends_on_something_outside_the_seed_is_caught() {
    // Each simulator gets another seed: the random cells differ, as a stray source of randomness would make them.
    let seed = Cell::new(1);
    let make = || {
        seed.set(seed.get() + 1);
        simulator(SimConfig {
            seed: seed.get(),
            ..SimConfig::default()
        })
    };
    let outcome = (0..5).map(|_| run_twice(make, scenario)).find(Result::is_err);
    let Some(Err(RunTwiceError::Diverged(divergence))) = outcome else {
        panic!("no divergence over five seed pairs: {outcome:?}");
    };
    assert!(divergence.line > 1);
    assert_ne!(divergence.first, divergence.second);
}

#[test]
fn the_simulator_runs_the_games_registry() {
    let mut sim = Simulator::with_game(content(), SimConfig::default()).unwrap();
    sim.store_mut().insert(character(1, TOWN, CellPos::new(12, 6)));
    let a = sim.enter(login(1, CH1, Region::English)).unwrap();
    // The game's systems send the map join (presence: `docs/spec/world/entry.md`), and the player stands on its cell.
    let received = sim.received(a).unwrap();
    assert!(
        received.iter().any(|line| line == "at 1 1 12 6 2 0 1 -1"),
        "{received:?}"
    );
    let world = sim.shard(0).unwrap().world();
    let player = world.player_by_session(SessionId::new(1)).unwrap();
    assert_eq!(
        world.player(player).unwrap().location().unwrap().cell,
        CellPos::new(12, 6)
    );
}

/// The client's keep-alive (`0`, every 10 seconds) stays in the lobby over TCP; the simulator keeps it from the shard
/// the same way, so it is neither dispatched nor counted as an unknown packet.
#[test]
fn a_keepalive_never_reaches_the_shard() {
    let mut sim = simulator(SimConfig::default());
    let a = sim.enter(login(1, CH1, Region::English)).unwrap();
    let b = sim.enter(login(2, CH1, Region::English)).unwrap();
    sim.received(b).unwrap();
    sim.send(a, &["0", "say after", "0"]).unwrap();
    assert_eq!(sim.received(b).unwrap(), owned(&["say 1 after"]));
    let stats = sim.shard(0).unwrap().stats();
    assert_eq!((stats.packets, stats.unknown_packets), (1, 0));
}

/// The server's systems on two channels, one shard each; characters 1 to 4 in the town of channel 1.
fn server_on_two_channels() -> Simulator {
    let config = SimConfig {
        channels: vec![CH1, CH2],
        shards: 2,
        ..SimConfig::default()
    };
    let registry = testkit::replay::server_registry().unwrap();
    let mut sim = Simulator::new(content(), Arc::new(registry), &config);
    for n in 1..=4 {
        sim.store_mut()
            .insert(character(n, TOWN, CellPos::new(10 + u16::try_from(n).unwrap(), 6)));
    }
    sim
}

fn move_channel(sim: &mut Simulator, args: &str) {
    sim.command(CH1, "channel.move", args, testkit::sim::CommandCaller::Operator)
        .unwrap()
        .unwrap();
}

/// `docs/spec/world/channels.md` §1: the simulator carries a channel move out as the host does. Once the save before
/// it is written, the client gets `mz` with the simulator's address of the channel and its slot, then `it 3`, and its
/// connection ends; the character enters the other channel where the save put it.
#[test]
fn a_channel_move_sends_the_client_on_once_its_save_is_written() {
    let mut sim = server_on_two_channels();
    let moving = sim.enter(login(1, CH1, Region::English)).unwrap();
    let watcher = sim.enter(login(2, CH1, Region::English)).unwrap();
    sim.send(moving, &["walk 12 7 0 14"]).unwrap();
    sim.received(moving).unwrap();
    sim.received(watcher).unwrap();

    move_channel(&mut sim, "channel=2 player=Hero1");
    assert_eq!(sim.received(moving).unwrap(), owned(&["mz 127.0.0.1 4002 0", "it 3"]));
    assert!(sim.is_closed(moving));
    assert_eq!(sim.moved_to(moving), Some(CH2));
    // Council B S5: the ticket is taken once, as the lobby takes it; where the session was sent stays known.
    assert_eq!(sim.claim_move(moving), Some(CH2));
    assert_eq!(sim.claim_move(moving), None);
    assert_eq!(sim.moved_to(moving), Some(CH2));
    assert_eq!(sim.claim_move(watcher), None, "no move, no ticket");
    assert_eq!(sim.received(watcher).unwrap(), owned(&["out 1 1"]));
    let saved = sim
        .events()
        .iter()
        .position(|e| matches!(e, HostEvent::Saved { version: 2, .. }));
    let moved = sim.events().iter().position(|e| matches!(e, HostEvent::Moved { .. }));
    assert!(saved < moved, "the save first: {:?}", sim.events());
    assert_eq!(
        sim.store().position(CharacterId::new(1)),
        Some((TOWN, CellPos::new(12, 7)))
    );

    let there = sim
        .enter_from(login(1, CH2, Region::English), ids::CharacterSlot::new(0))
        .unwrap();
    let lines = sim.received(there).unwrap();
    assert!(lines.contains(&"at 1 1 12 7 2 0 1 -1".to_owned()), "{lines:?}");
}

/// `channels.md` §1 step 3, §2: a save that is not written cancels the move, and so does a channel no shard owns:
/// no `mz`, the client stays connected.
#[test]
fn a_channel_move_whose_save_is_refused_or_whose_channel_nobody_owns_is_cancelled() {
    let mut sim = server_on_two_channels();
    let moving = sim.enter(login(1, CH1, Region::English)).unwrap();
    sim.send(moving, &["walk 12 7 0 14"]).unwrap();
    sim.received(moving).unwrap();
    // A newer row in the store: the world's save (version 2) is refused as stale.
    sim.store_mut().insert(CharacterRecord {
        items: Default::default(),
        progress: Default::default(),
        save_version: 9,
        ..character(1, TOWN, CellPos::new(11, 6))
    });
    move_channel(&mut sim, "channel=2 player=Hero1");
    assert!(sim.events().iter().any(|e| matches!(
        e,
        HostEvent::Saved {
            version: 2,
            applied: false,
            ..
        }
    )));
    assert!(sim.received(moving).unwrap().is_empty());
    assert!(!sim.is_closed(moving));
    assert_eq!(sim.moved_to(moving), None);

    move_channel(&mut sim, "channel=9 player=Hero1");
    assert!(sim.received(moving).unwrap().is_empty());
    assert!(!sim.is_closed(moving));
}

/// Review R1-2, the simulator's barriers as the host's worker keeps them: a joint save parked by a failure, then a save
/// with realm rows queued behind it (its retry fails too), then another: the last one unparks the first, and all
/// three are written in order; no reservation is left.
#[test]
fn a_parked_barrier_is_written_again_when_another_queues_behind_it() {
    let mut sim = simulator(SimConfig::default());
    let a = sim.enter(login(1, CH1, Region::English)).unwrap();
    sim.enter(login(2, CH1, Region::English)).unwrap();
    sim.advance(1_000).unwrap();
    let version = |sim: &Simulator, n| sim.store().get(CharacterId::new(n)).unwrap().save_version;
    let before = (version(&sim, 1), version(&sim, 2));
    sim.store_mut().fail_next(2);
    sim.send(a, &["jointsave 2"]).unwrap();
    sim.advance(1_000).unwrap();
    sim.send(a, &["reserve 5"]).unwrap();
    sim.advance(1_000).unwrap();
    assert_eq!(sim.realm().reservations().len(), 1, "held behind the parked joint save");
    assert_eq!((version(&sim, 1), version(&sim, 2)), before, "nothing stored yet");
    sim.send(a, &["reserve 6"]).unwrap();
    sim.advance(1_000).unwrap();
    assert!(sim.realm().reservations().is_empty(), "every barrier written");
    assert!(version(&sim, 1) > before.0 && version(&sim, 2) > before.1);
}
