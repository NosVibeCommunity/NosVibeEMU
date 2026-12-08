//! Recordings replayed (`docs/spec/toolkit/recorder.md`): made in the simulator, and made on the real world's runtime
//! through `record.start` and `record.stop`, then read from the file and replayed with the server's systems.

use crate::support::{CLOSE_WAIT, on_memory};
use content::{CellPos, Content};
use control::{CommandsBuilder, Control, Mode};
use ids::{AccountId, ChannelId, CharacterId, Class, Gender, HairColor, HairStyle, MapId};
use persistence::{AccountStatus, Repositories, Role};
use serde_json::{Map, Value, json};
use shard::{CharacterRecord, Recording};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use testkit::budgets::{BENCH_MV, StepBench};
use testkit::harness::{WorldServer, synthetic_content, test_config};
use testkit::replay::{Event, ReplayFileError, replay, replay_file};
use testkit::sim::{Login, SimConfig, Simulator};

const CH1: ChannelId = ChannelId::new(1);

/// The folder of the synthetic content, which `replay_file` loads.
fn synthetic_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content")
}

fn character(n: u64, map: u16, x: u16, y: u16) -> CharacterRecord {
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
        map: MapId::new(map),
        cell: CellPos::new(x, y),
        items: Default::default(),
        progress: Default::default(),
        save_version: 1,
    }
}

fn login(n: u64) -> Login {
    Login {
        account: AccountId::new(n),
        role: testkit::sim::Role::Player,
        character: CharacterId::new(n),
        channel: CH1,
        region: testkit::sim::Region::English,
    }
}

/// A recording started with players in the world (presence's join sequences, saves and wind-downs), replayed with
/// the server's systems.
#[test]
fn a_simulator_recording_replays() {
    let content: Arc<Content> = synthetic_content();
    let mut sim = Simulator::with_game(Arc::clone(&content), SimConfig::default()).unwrap();
    for n in 1..=4 {
        sim.store_mut()
            .insert(character(n, 1, 10 + u16::try_from(n).unwrap(), 6));
    }
    let one = sim.enter(login(1)).unwrap();
    let _two = sim.enter(login(2)).unwrap();
    sim.advance(5_000).unwrap();
    sim.start_recording(CH1).unwrap().unwrap();
    let three = sim.enter(login(3)).unwrap();
    sim.send(one, &["nothing_handles_this 1"]).unwrap();
    sim.disconnect(three).unwrap();
    sim.advance(400_000).unwrap();
    let _four = sim.enter(login(4)).unwrap();
    sim.disconnect(one).unwrap();
    sim.advance(400_000).unwrap();
    let recording = sim.stop_recording(CH1).unwrap().unwrap();
    assert_eq!(recording.snapshot.players.len(), 2);
    let replayed = replay(&recording, Arc::clone(&content)).unwrap();
    assert!(replayed.packets > 10, "{} packets", replayed.packets);
    // Through the file too.
    let read = Recording::from_text(&recording.to_text()).unwrap();
    replay(&read, content).unwrap();
}

/// A recording started while a player has an NPC's window open and a potion just used (format 13, task 7.3): the
/// snapshot holds both, the text round-trips, and the replay's next potion still waits and its next button still
/// finds its window's NPC.
#[test]
fn a_recording_keeps_the_open_window_and_the_potion_wait() {
    use game_api::items::{ItemInstance, ItemPlace, ItemsSnapshot};
    let content: Arc<Content> = synthetic_content();
    let mut sim = Simulator::with_game(Arc::clone(&content), SimConfig::default()).unwrap();
    let mut record = character(1, 1, 18, 3);
    record.hp = 100;
    let potion = ItemInstance::new(ids::ItemInstanceId::new(100_001), ids::ItemVnum::new(1001), 5);
    record.items = Box::new(ItemsSnapshot {
        items: vec![(ItemPlace::Pocket(ids::Pocket::Main, 0), potion)],
        ..ItemsSnapshot::default()
    });
    sim.store_mut().insert(record);
    let one = sim.enter(login(1)).unwrap();
    sim.send(one, &["n_run 2 0 2 1", "u_i 1 1 1 0"]).unwrap();
    sim.start_recording(CH1).unwrap().unwrap();
    sim.send(one, &["u_i 1 1 1 0", "n_run 10 0 2 1"]).unwrap();
    sim.advance(1_000).unwrap();
    sim.send(one, &["u_i 1 1 1 0"]).unwrap();
    let recording = sim.stop_recording(CH1).unwrap().unwrap();
    let player = recording.snapshot.players.first().unwrap();
    assert!(player.window.is_some_and(|w| w.npc.is_some()), "{:?}", player.window);
    assert!(player.potion.is_some());
    let read = Recording::from_text(&recording.to_text()).unwrap();
    assert_eq!(
        read.snapshot.players.first().map(|p| (p.window, p.potion)),
        Some((player.window, player.potion))
    );
    replay(&read, content).unwrap();
}

/// Council R1-4: a recording started while a player has game master overrides (D175) keeps them: the replay's sheet
/// rebuild keeps the overridden speed (no `cond` the recording did not send) and its kill is refused in god mode, as
/// recorded. A recording made before the field was written reads as none.
#[test]
fn a_recording_keeps_the_game_master_overrides() {
    use testkit::sim::CommandCaller;
    let content: Arc<Content> = synthetic_content();
    let mut sim = Simulator::with_game(Arc::clone(&content), SimConfig::default()).unwrap();
    sim.store_mut().insert(character(1, 1, 12, 6));
    sim.enter(login(1)).unwrap();
    let command =
        |sim: &mut Simulator, name: &str, args: &str| sim.command(CH1, name, args, CommandCaller::Operator).unwrap();
    command(&mut sim, "player.speed", "speed=40 player=Hero1").unwrap();
    command(&mut sim, "player.godmode", "state=on player=Hero1").unwrap();
    sim.start_recording(CH1).unwrap().unwrap();
    command(&mut sim, "player.level", "level=3 player=Hero1").unwrap();
    assert!(command(&mut sim, "player.kill", "player=Hero1").is_err(), "god mode");
    let recording = sim.stop_recording(CH1).unwrap().unwrap();
    let gm = recording.snapshot.players.first().unwrap().gm;
    assert_eq!((gm.speed, gm.god_mode), (Some(40), true));
    let text = recording.to_text();
    assert!(text.contains(" gm=40,-,-,1"), "{text}");
    let read = Recording::from_text(&text).unwrap();
    assert_eq!(read.snapshot.players.first().unwrap().gm, gm);
    replay(&read, Arc::clone(&content)).unwrap();
    // Without the field (a recording of the format's earlier writers): no override.
    let old = Recording::from_text(&text.replace(" gm=40,-,-,1", "")).unwrap();
    assert!(old.snapshot.players.first().unwrap().gm.is_empty());
}

/// A recording started on a shard whose tables have holes (a player left, an instance wound down) replays the same
/// keys: a new player takes the freed slot, a new instance the freed slot at its next generation, and the replies
/// that name them, the table walks (`players.list`, the shutdown's saves) and the broadcasts match.
#[test]
fn a_recording_restores_the_tables_layout() {
    let content: Arc<Content> = synthetic_content();
    let registry = Arc::new(testkit::replay::server_registry().unwrap());
    let mut sim = Simulator::new(Arc::clone(&content), registry, &SimConfig::default());
    for n in 1..=3 {
        sim.store_mut()
            .insert(character(n, 1, 10 + u16::try_from(n).unwrap(), 6));
    }
    for n in 4..=6 {
        sim.store_mut().insert(character(n, 2, 3, 10));
    }
    let _one = sim.enter(login(1)).unwrap();
    let two = sim.enter(login(2)).unwrap();
    let _three = sim.enter(login(3)).unwrap();
    let four = sim.enter(login(4)).unwrap();
    // A hole in the players table, and the field's instance wound down: its slot is free at generation 1.
    sim.disconnect(two).unwrap();
    sim.disconnect(four).unwrap();
    sim.advance(400_000).unwrap();
    let operator = shard::CommandCaller::Operator;
    let maps = sim.command(CH1, "maps.list", "", operator).unwrap().unwrap();
    assert!(!maps.contains("\"map\":2"), "{maps}");

    sim.start_recording(CH1).unwrap().unwrap();
    let recording_start = sim.shard_of(CH1).unwrap().now();
    let _five = sim.enter(login(5)).unwrap();
    let _six = sim.enter(login(6)).unwrap();
    let maps = sim.command(CH1, "maps.list", "", operator).unwrap().unwrap();
    assert!(maps.contains("#1"), "the field's instance reuses a slot: {maps}");
    let _ = sim.command(CH1, "players.list", "", operator).unwrap().unwrap();
    sim.shutdown().unwrap();
    let recording = sim.stop_recording(CH1).unwrap().unwrap();
    assert_eq!(recording.snapshot.now, recording_start);
    assert!(!recording.snapshot.free_players.is_empty());
    assert!(!recording.snapshot.free_instances.is_empty());

    let read = Recording::from_text(&recording.to_text()).unwrap();
    assert_eq!(read, recording);
    replay(&read, content).unwrap();
}

/// The recorder's memory stays within its limit under a flood of output: its events (slots and what they own) are
/// counted against the limit, and it keeps nothing per session. Measured with the counting allocator on the thread
/// that drives the shard.
#[test]
fn a_recording_stays_within_its_memory_limit() {
    const LIMIT: usize = 1024 * 1024;
    let mut bench = StepBench::new(synthetic_content(), 10, MapId::new(1), CellPos::new(12, 6)).unwrap();
    let a = format!("{BENCH_MV} 13 6 1 11");
    let b = format!("{BENCH_MV} 12 6 1 11");
    // Warm: the bench's own buffers.
    for n in 0..200 {
        bench.send(1 + n % 10, &[if n % 20 < 10 { &a } else { &b }]);
    }
    assert!(telemetry::installed());
    let before = telemetry::thread_counters();
    bench.shard_mut().start_recording_with_limit(LIMIT).unwrap();
    for n in 0..20_000 {
        bench.send(1 + n % 10, &[if n % 20 < 10 { &a } else { &b }]);
    }
    let kept = bench.shard().recording_bytes().unwrap();
    let used = telemetry::thread_counters().since(before);
    let live = used.allocated_bytes - used.freed_bytes;
    let recording = bench.shard_mut().stop_recording().unwrap();
    assert!(recording.truncated, "the flood fills the limit");
    assert!(kept <= LIMIT, "{kept} bytes counted");
    assert!(kept > LIMIT * 3 / 4, "{kept} bytes counted: the limit is used");
    // Beyond the events: the snapshot of 10 players and the scratch space of one packet.
    assert!(
        live <= (LIMIT + 64 * 1024) as u64,
        "{live} bytes held by the recorder for a limit of {LIMIT}"
    );
}

/// The world with the server's systems and commands, recording into `recordings`.
struct World {
    server: WorldServer,
    control: Arc<Control>,
}

impl World {
    async fn start(repos: Repositories, recordings: &Path) -> Self {
        Self::start_with(repos, recordings, testkit::replay::server_registry().unwrap()).await
    }

    async fn start_with(repos: Repositories, recordings: &Path, registry: game_api::Registry) -> Self {
        let registry = Arc::new(registry);
        let mut config = test_config();
        config.creation_cooldown = Duration::ZERO;
        let mut world = WorldServer::world_config(&config);
        world.recordings = recordings.to_path_buf();
        let server = WorldServer::start(config, repos, Arc::clone(&registry), &world)
            .await
            .expect("binding loopback ports");
        let mut commands = CommandsBuilder::new(Mode::Development);
        commands.shard_commands(&registry);
        server.runtime.register_commands(&mut commands);
        let control = Arc::new(Control::new(commands.build().unwrap(), server.runtime.dispatch()));
        Self { server, control }
    }

    async fn ok(&self, command: &str, args: Value) -> Value {
        let Value::Object(args) = args else { panic!() };
        let answer = self
            .control
            .call_json(command, &args)
            .await
            .unwrap_or_else(|e| panic!("{command}: {e}"));
        serde_json::from_str(&answer).unwrap()
    }
}

fn scratch_dir(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nosvibe-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

/// Done when (phase 2): "a recording made on a live server replays in the simulator with the same transcript".
#[test]
fn a_recording_of_the_runtime_replays_from_its_file() {
    on_memory(a_recording_of_the_runtime_replays_from_its_file_case);
}

async fn a_recording_of_the_runtime_replays_from_its_file_case(repos: Repositories) {
    let dir = scratch_dir("recordings");
    let world = World::start(repos, &dir).await;
    for name in ["alice", "bob", "carol"] {
        world
            .server
            .server
            .account_with(name, "secret", Role::Player, AccountStatus::Active)
            .await;
    }
    let mut alice = world.server.in_world("alice", "secret", 1).await.unwrap();
    alice.wait_for("c_map", CLOSE_WAIT).await.unwrap();

    let started = world.ok("record.start", json!({ "channel": 1 })).await;
    assert_eq!(started[0]["recording"], json!(true), "{started}");
    assert_eq!(started[0]["players"], json!(1));
    // Twice is refused, and says why.
    let again = world.ok("record.start", json!({ "channel": 1 })).await;
    assert_eq!(again[0]["recording"], json!(false), "{again}");

    let mut bob = world.server.in_world("bob", "secret", 1).await.unwrap();
    bob.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    alice.wait_for("in", CLOSE_WAIT).await.unwrap();
    // A command through the shard: a teleport on the map, then to another map.
    world
        .ok("player.teleport", json!({ "player": "aliceHero", "x": 3, "y": 1 }))
        .await;
    bob.wait_for("tp", CLOSE_WAIT).await.unwrap();
    world
        .ok("player.teleport", json!({ "player": "bobHero", "map": 2 }))
        .await;
    bob.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    alice.send("nothing_handles_this 1").await.unwrap();
    let mut carol = world.server.in_world("carol", "secret", 1).await.unwrap();
    carol.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    bob.close().await;
    // The host's inputs since the clock's rework: injected lines (a packet, and a `$` line, which the host takes out
    // before the shard reads the batch: the recording holds the packet only), clock changes as inbox messages
    // (running, then frozen again: each runs what became due at the shard's time), and an advance drained before it
    // is answered (the periodic saves it made due).
    let injected = world
        .ok(
            "packets.inject",
            json!({ "player": "aliceHero", "direction": "in", "line": "nothing_handles_this 2" }),
        )
        .await;
    assert_eq!(injected["sent"], json!(true), "{injected}");
    let injected = world
        .ok(
            "packets.inject",
            json!({ "player": "aliceHero", "direction": "in", "line": "$players" }),
        )
        .await;
    assert_eq!(injected["answered"], json!(true), "{injected}");
    world.ok("time.freeze", json!({ "state": "off" })).await;
    world.ok("time.freeze", json!({ "state": "on" })).await;
    let advanced = world.ok("time.advance", json!({ "ms": 400_000 })).await;
    assert!(advanced["now_ms"].as_u64().unwrap() >= 400_000, "{advanced}");
    // Every step above is in the shard: a command waits behind them.
    let _ = world.ok("players.list", Value::Object(Map::new())).await;

    let stopped = world.ok("record.stop", Value::Object(Map::new())).await;
    let files: Vec<&Value> = stopped
        .as_array()
        .unwrap()
        .iter()
        .filter(|answer| answer.get("file").is_some())
        .collect();
    let [answer] = files.as_slice() else {
        panic!("one shard recorded: {stopped}")
    };
    assert_eq!(answer["truncated"], json!(false));
    let path = PathBuf::from(answer["file"].as_str().unwrap());
    assert!(path.starts_with(&dir));
    let replayed = replay_file(&path, &synthetic_root()).unwrap();
    assert!(replayed.packets > 10, "{} packets", replayed.packets);
    assert!(replayed.recording.events.iter().any(|event| matches!(
        event,
        testkit::replay::Event::Message {
            message: shard::Inbound::Command { .. },
            ..
        }
    )));

    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("| nothing_handles_this 2"), "{text}");
    assert!(!text.contains("$players"), "{text}");
    assert!(text.lines().any(|line| line.ends_with(" timers")), "{text}");
    assert!(text.contains("< Save {"), "{text}");
    // Edited, it fails at the first difference.
    let edited = dir.join("edited.nvrec");
    let command = text
        .lines()
        .find(|line| line.contains("name=player.teleport") && line.contains("aliceHero"))
        .unwrap_or_else(|| panic!("{text}"));
    assert!(command.contains("x=3"), "{command}");
    std::fs::write(&edited, text.replacen(command, &command.replace("x=3", "x=4"), 1)).unwrap();
    assert!(matches!(
        replay_file(&edited, &synthetic_root()),
        Err(ReplayFileError::Replay(shard::record::ReplayError::Diverged(_)))
    ));
    drop((alice, carol));
    world.server.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// Movement and portals (tasks 2.7, 2.8) recorded and replayed (`recorder.md` §2): the recording starts after a walk
/// and a rest, so its snapshot carries the walk's expected end and the rest's time (they decide the next walk's
/// check); then walks (one accepted, one refused), a portal (`preq`, a map change), a teleport and a channel move.
#[test]
fn a_recording_of_walks_portals_and_a_channel_move_replays() {
    on_memory(a_recording_of_walks_portals_and_a_channel_move_replays_case);
}

async fn a_recording_of_walks_portals_and_a_channel_move_replays_case(repos: Repositories) {
    let dir = scratch_dir("movement-recordings");
    let world = World::start(repos, &dir).await;
    for name in ["alice", "bob"] {
        world
            .server
            .server
            .account_with(name, "secret", Role::Player, AccountStatus::Active)
            .await;
    }
    let mut alice = world.server.in_world("alice", "secret", 1).await.unwrap();
    alice.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    let mut bob = world.server.in_world("bob", "secret", 1).await.unwrap();
    bob.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    alice.wait_for("in", CLOSE_WAIT).await.unwrap();
    // Alice next to the town's portal to the field, on (22, 6) of the synthetic content; a walk and a rest.
    world
        .ok("player.teleport", json!({ "player": "aliceHero", "x": 19, "y": 6 }))
        .await;
    bob.wait_for("tp", CLOSE_WAIT).await.unwrap();
    alice.walk(20, 6, 11).await.unwrap();
    bob.wait_for("mv", CLOSE_WAIT).await.unwrap();
    let players = world.ok("players.list", Value::Object(Map::new())).await;
    let alice_id = players
        .as_array()
        .unwrap()
        .iter()
        .find(|p| p["name"] == "aliceHero")
        .and_then(|p| p["character"].as_u64())
        .unwrap();
    alice.send(&format!("rest 1 1 {alice_id}")).await.unwrap();
    bob.wait_for("rest", CLOSE_WAIT).await.unwrap();

    let started = world.ok("record.start", json!({ "channel": 1 })).await;
    assert_eq!(started[0]["recording"], json!(true), "{started}");
    alice.send(&format!("rest 1 1 {alice_id}")).await.unwrap();
    alice.walk(22, 6, 11).await.unwrap();
    bob.wait_for("mv", CLOSE_WAIT).await.unwrap();
    // Too far: refused, `tp` back to the map.
    alice.walk(22 + 40, 6, 11).await.unwrap();
    bob.wait_for("tp", CLOSE_WAIT).await.unwrap();
    // Past the portal cooldown since alice entered the map (`portals.md` §2).
    world.ok("time.advance", json!({ "ms": 3000 })).await;
    alice.send("preq").await.unwrap();
    bob.wait_for("out", CLOSE_WAIT).await.unwrap();
    alice.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    // Bob is sent to channel 2: the save, then the host's move (`mz`, `it`, the end of the connection).
    let moved = world
        .ok("channel.move", json!({ "player": "bobHero", "channel": 2 }))
        .await;
    assert_eq!(moved["channel"], json!(2), "{moved}");
    bob.wait_for("mz", CLOSE_WAIT).await.unwrap();
    assert!(bob.closed_within(CLOSE_WAIT).await, "the move ends the connection");
    // Every step above is in the shard: a command waits behind them.
    let _ = world.ok("players.list", Value::Object(Map::new())).await;

    let stopped = world.ok("record.stop", json!({ "channel": 1 })).await;
    let file = stopped[0]["file"]
        .as_str()
        .unwrap_or_else(|| panic!("the shard recorded: {stopped}"));
    let path = PathBuf::from(file);
    let replayed = replay_file(&path, &synthetic_root()).unwrap();
    assert!(replayed.packets > 5, "{} packets", replayed.packets);
    let text = std::fs::read_to_string(&path).unwrap();
    // The snapshot holds the walk with its end and the rest's time.
    let snapshot = text
        .lines()
        .find(|line| line.starts_with("player ") && line.contains("name=aliceHero"))
        .unwrap_or_else(|| panic!("{text}"));
    assert!(snapshot.contains("last_walk=19,6,20,6,"), "{snapshot}");
    assert!(!snapshot.contains("rested_at=-"), "{snapshot}");
    for input in ["| walk 22 6 ", "| preq", "| rest 1 1 ", "name=channel.move"] {
        assert!(text.contains(input), "{input}: {text}");
    }
    assert!(text.contains("< ChannelMove {"), "{text}");
    // Edited (the refused walk made a short one), it fails at the first difference.
    let edited = dir.join("edited.nvrec");
    std::fs::write(&edited, text.replacen("| walk 62 6 ", "| walk 21 6 ", 1)).unwrap();
    assert!(matches!(
        replay_file(&edited, &synthetic_root()),
        Err(ReplayFileError::Replay(shard::record::ReplayError::Diverged(_)))
    ));
    drop(alice);
    world.server.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}

/// `record.stop` into a folder that cannot be made: every shard reports its error and keeps its recording (a new one
/// is refused meanwhile); the next `record.stop`, once the folder can be made, writes them, whole, and they replay.
#[test]
fn a_recording_that_cannot_be_written_is_kept_for_the_next_stop() {
    on_memory(a_recording_that_cannot_be_written_is_kept_for_the_next_stop_case);
}

async fn a_recording_that_cannot_be_written_is_kept_for_the_next_stop_case(repos: Repositories) {
    let root = scratch_dir("unwritable");
    std::fs::create_dir_all(&root).unwrap();
    // A file where the folder should be.
    let dir = root.join("recordings");
    std::fs::write(&dir, "in the way").unwrap();
    let world = World::start(repos, &dir).await;
    world
        .server
        .server
        .account_with("alice", "secret", Role::Player, AccountStatus::Active)
        .await;
    let started = world.ok("record.start", Value::Object(Map::new())).await;
    let shards = started.as_array().unwrap().len();
    assert!(shards >= 2, "{started}");
    let mut alice = world.server.in_world("alice", "secret", 1).await.unwrap();
    alice.wait_for("c_map", CLOSE_WAIT).await.unwrap();

    let failed = world.ok("record.stop", Value::Object(Map::new())).await;
    let failed = failed.as_array().unwrap();
    assert_eq!(failed.len(), shards, "every shard answers: {failed:?}");
    for answer in failed {
        assert!(answer["error"].is_string(), "{answer}");
        assert_eq!(answer["kept"], json!(true), "{answer}");
    }
    let again = world.ok("record.start", json!({ "channel": 1 })).await;
    assert_eq!(again[0]["recording"], json!(false), "{again}");

    std::fs::remove_file(&dir).unwrap();
    let written = world.ok("record.stop", Value::Object(Map::new())).await;
    let files: Vec<PathBuf> = written
        .as_array()
        .unwrap()
        .iter()
        .map(|answer| PathBuf::from(answer["file"].as_str().unwrap_or_else(|| panic!("{written}"))))
        .collect();
    assert_eq!(files.len(), shards);
    for file in &files {
        replay_file(file, &synthetic_root()).unwrap();
    }
    // Only the recordings: no temporary file is left.
    assert_eq!(std::fs::read_dir(&dir).unwrap().count(), shards);
    drop(alice);
    world.server.stop().await;
    let _ = std::fs::remove_dir_all(root);
}

/// `record.start` and `record.stop` answer every shard, one that is gone included, and go on to the next: a shard
/// poisoned by an engine panic is reported, the other one records and writes its file (council K5).
#[test]
fn a_shard_that_is_gone_is_reported_and_the_others_record() {
    on_memory(a_shard_that_is_gone_is_reported_and_the_others_record_case);
}

async fn a_shard_that_is_gone_is_reported_and_the_others_record_case(repos: Repositories) {
    /// A panic the shard cannot contain (its payload panics again when dropped): it poisons the shard.
    struct Bomb;
    impl Drop for Bomb {
        fn drop(&mut self) {
            panic!("the engine broke");
        }
    }
    fn poison(r: &mut game_api::Registrar<'_>) {
        r.packet("poison", |_, _, _| std::panic::panic_any(Bomb));
    }
    let root = scratch_dir("gone");
    let dir = root.join("recordings");
    let mut builder = game::builder();
    builder
        .add(runtime::WORLD_COMMANDS, runtime::register_world_commands)
        .add("poison", poison);
    let world = World::start_with(repos, &dir, builder.build().unwrap()).await;
    world
        .server
        .server
        .account_with("alice", "secret", Role::Player, AccountStatus::Active)
        .await;
    let mut alice = world.server.in_world("alice", "secret", 1).await.unwrap();
    alice.wait_for("c_map", CLOSE_WAIT).await.unwrap();
    alice.send("poison").await.unwrap();
    assert!(
        alice.closed_within(CLOSE_WAIT).await,
        "the shard of channel 1 is poisoned"
    );

    let started = world.ok("record.start", Value::Object(Map::new())).await;
    let started = started.as_array().unwrap();
    assert!(started.len() >= 2, "every shard answers: {started:?}");
    assert_eq!(started[0]["recording"], json!(false), "{started:?}");
    assert_eq!(started[0]["error"], json!("a shard is gone"), "{started:?}");
    assert!(
        started[1..].iter().all(|answer| answer["recording"] == json!(true)),
        "the others started: {started:?}"
    );
    let stopped = world.ok("record.stop", Value::Object(Map::new())).await;
    let stopped = stopped.as_array().unwrap();
    assert_eq!(stopped.len(), started.len(), "{stopped:?}");
    assert!(stopped[0]["error"].is_string(), "{stopped:?}");
    for answer in &stopped[1..] {
        let file = answer["file"].as_str().unwrap_or_else(|| panic!("{answer}"));
        replay_file(Path::new(file), &synthetic_root()).unwrap();
    }
    drop(alice);
    world.server.stop().await;
    let _ = std::fs::remove_dir_all(root);
}

/// Prepares `changes` against the version `sim` runs on and commits it to every shard; the new version.
fn reload(sim: &mut Simulator, current: &Content, changes: content::ChangeSet) -> Arc<Content> {
    let (next, diff, _) = content::prepare(current, changes).unwrap().into_parts();
    let next = Arc::new(next);
    sim.commit_content(Arc::clone(&next), Arc::new(diff)).unwrap();
    next
}

/// Writes every file of a version into `dir`: the content folder a recording started on it replays with.
fn write_folder(content: &Content, dir: &Path) {
    for (path, bytes) in content.source().files() {
        let file = dir.join(path);
        std::fs::create_dir_all(file.parent().unwrap()).unwrap();
        std::fs::write(file, bytes).unwrap();
    }
}

/// Done when (phase 3): "a recording made across two reloads and a rollback replays in the simulator with one content
/// folder" (D46). Players walk, take portals and are moved by the reconcilers between the reloads; the recording is
/// read from its file and replayed from the synthetic folder; one started after a reload replays from that version's
/// folder.
#[test]
fn a_recording_across_two_reloads_and_a_rollback_replays_with_one_folder() {
    let first = synthetic_content();
    let mut sim = Simulator::with_game(Arc::clone(&first), SimConfig::default()).unwrap();
    for n in 1..=3 {
        sim.store_mut()
            .insert(character(n, 1, 10 + u16::try_from(n).unwrap(), 6));
    }
    let one = sim.enter(login(1)).unwrap();
    let two = sim.enter(login(2)).unwrap();
    sim.advance(5_000).unwrap();
    sim.start_recording(CH1).unwrap().unwrap();

    let focus = content::probe::focus(&first, Class::Swordsman).unwrap();
    // The portals, then the grid under the players.
    let portals = content::probe::mutation(content::reload::ContentPart::Portals, &first, &focus).unwrap();
    let second = reload(&mut sim, &first, portals);
    sim.send(one, &["walk 13 6 0 14"]).unwrap();
    let grid = content::probe::mutation(content::reload::ContentPart::MapGrid, &second, &focus).unwrap();
    let third = reload(&mut sim, &second, grid);
    let _three = sim.enter(login(3)).unwrap();
    sim.advance(3_000).unwrap();
    // Back to the first version's files: a fourth version with the first one's digest.
    let back = content::ChangeSet::between(third.source(), first.source());
    let fourth = reload(&mut sim, &third, back);
    assert_eq!(fourth.digest(), first.digest());
    sim.send(two, &["walk 21 6 0 14"]).unwrap();
    sim.advance(400_000).unwrap();
    let recording = sim.stop_recording(CH1).unwrap().unwrap();
    assert!(!recording.truncated);
    let versions: Vec<u64> = recording
        .events
        .iter()
        .filter_map(|event| match event {
            Event::Content { version, .. } => Some(version.get()),
            _ => None,
        })
        .collect();
    assert_eq!(versions, [2, 3, 4]);

    let dir = scratch_dir("reloads");
    std::fs::create_dir_all(&dir).unwrap();
    let path = dir.join("reloads.nvrec");
    std::fs::write(&path, recording.to_text()).unwrap();
    let replayed = replay_file(&path, &synthetic_root()).unwrap();
    assert_eq!(replayed.events, recording.events.len());

    // Started on version 4: replayed from a folder holding version 4's files (written out here; the same files as the
    // first version's, after the rollback), loaded as version 4.
    sim.start_recording(CH1).unwrap().unwrap();
    let music = content::probe::mutation(content::reload::ContentPart::MapAttributes, &fourth, &focus).unwrap();
    reload(&mut sim, &fourth, music);
    sim.send(two, &["walk 20 6 0 14"]).unwrap();
    let later = sim.stop_recording(CH1).unwrap().unwrap();
    assert_eq!(later.header.content.version, 4);
    let folder = dir.join("version-4");
    write_folder(&fourth, &folder);
    let path = dir.join("later.nvrec");
    std::fs::write(&path, later.to_text()).unwrap();
    replay_file(&path, &folder).unwrap();
    // A folder that does not load is refused before anything runs.
    assert!(matches!(
        replay_file(&path, &dir.join("missing")),
        Err(ReplayFileError::Content(_))
    ));
    let _ = std::fs::remove_dir_all(dir);
}

/// Council P3A r2: a version holds the grids its maps use, as a folder load does. A recording started after the field
/// was drawn on another grid, then rolled back, replays from the folder of the version it started on: the rollback's
/// change set carries the field's former grid, which that folder's load does not read.
#[test]
fn a_rollback_of_a_client_map_change_replays_from_the_folder_the_recording_started_on() {
    let first = synthetic_content();
    let mut sim = Simulator::with_game(Arc::clone(&first), SimConfig::default()).unwrap();
    sim.store_mut().insert(character(1, 2, 3, 3));
    sim.store_mut().insert(character(2, 1, 11, 6));
    let _one = sim.enter(login(1)).unwrap();
    let two = sim.enter(login(2)).unwrap();
    sim.advance(5_000).unwrap();

    // The field drawn on a copy of its grid under another number: no map draws on grid 2 any more.
    let focus = content::probe::focus(&first, Class::Swordsman).unwrap();
    let redraw = content::probe::mutation(content::reload::ContentPart::MapGrid, &first, &focus).unwrap();
    let second = reload(&mut sim, &first, redraw);
    assert!(
        second.source().file("grids/2.bin").is_none(),
        "an unused grid is not kept"
    );
    sim.advance(1_000).unwrap();
    sim.start_recording(CH1).unwrap().unwrap();
    let back = content::ChangeSet::between(second.source(), first.source());
    assert!(back.get("grids/2.bin").is_some(), "the rollback carries the grid back");
    let third = reload(&mut sim, &second, back);
    assert_eq!(third.digest(), first.digest());
    sim.send(two, &["walk 12 6 0 14"]).unwrap();
    sim.advance(5_000).unwrap();
    let recording = sim.stop_recording(CH1).unwrap().unwrap();

    let dir = scratch_dir("redrawn");
    let folder = dir.join("version-2");
    write_folder(&second, &folder);
    assert!(!folder.join("grids/2.bin").exists());
    let path = dir.join("redrawn.nvrec");
    std::fs::write(&path, recording.to_text()).unwrap();
    replay_file(&path, &folder).unwrap();
    let _ = std::fs::remove_dir_all(dir);
}

/// Review of PR #11 (B4): a live rollback may bring back the slot gaps of the version it returns to (`format.md` §3,
/// "Gaps"), but the replay prepared every recorded change with the ordinary rule, so a rollback that reopened a gap was
/// refused. Recorded from a version whose item slot names a missing card: the card is added, then the change rolled
/// back; the recording replays from the folder.
#[test]
fn a_rollback_that_brings_back_a_gap_replays() {
    let dir = scratch_dir("gap-rollback");
    let folder = dir.join("content");
    write_folder(&synthetic_content(), &folder);
    let items = std::fs::read_to_string(folder.join("items/00.toml")).unwrap();
    let gap = items.replacen("second = 1, cast = 1", "second = 9, cast = 1", 1);
    assert_ne!(gap, items);
    std::fs::write(folder.join("items/00.toml"), gap).unwrap();
    let first = Arc::new(content::load(&folder).unwrap());
    assert_eq!(first.gaps().definitions.len(), 1);

    let mut versions = content::Versions::new(Arc::clone(&first), content::Origin::Start, 0, 8);
    let mut sim = Simulator::with_game(Arc::clone(&first), SimConfig::default()).unwrap();
    sim.store_mut().insert(character(1, 1, 11, 6));
    let one = sim.enter(login(1)).unwrap();
    sim.advance(5_000).unwrap();
    sim.start_recording(CH1).unwrap().unwrap();

    let cards = std::fs::read_to_string(folder.join("cards/00.toml")).unwrap();
    let mut changes = content::ChangeSet::new();
    changes.write(
        "cards/00.toml",
        format!("{cards}\n[[card]]\nid = 9\nname = 1\nlevel = 1\ngroup = 9\n").into_bytes(),
    );
    let added = versions.prepare(changes).unwrap();
    let added = versions
        .commit(added, content::Origin::Apply, 1, content::ChangeSet::new())
        .unwrap();
    assert!(added.content.gaps().definitions.is_empty());
    sim.commit_content(added.content, Arc::new(added.diff)).unwrap();
    sim.send(one, &["walk 12 6 0 14"]).unwrap();
    sim.advance(1_000).unwrap();

    let back = versions.prepare_rollback(content::ContentVersion::FIRST).unwrap();
    let back = versions
        .commit(
            back,
            content::Origin::Rollback {
                to: content::ContentVersion::FIRST,
            },
            2,
            content::ChangeSet::new(),
        )
        .unwrap();
    assert_eq!(back.content.digest(), first.digest());
    assert_eq!(back.content.gaps().definitions.len(), 1);
    sim.commit_content(back.content, Arc::new(back.diff)).unwrap();
    sim.advance(1_000).unwrap();
    let recording = sim.stop_recording(CH1).unwrap().unwrap();

    let path = dir.join("gap.nvrec");
    std::fs::write(&path, recording.to_text()).unwrap();
    let replayed = replay_file(&path, &folder).unwrap_or_else(|error| panic!("{error}"));
    assert_eq!(replayed.events, recording.events.len());
    let _ = std::fs::remove_dir_all(dir);
}

/// A recording started while buffs run on a player (a bleeding, a saved card) and on a monster (its overlay) carries
/// them as data (`docs/spec/combat/buffs.md` §1, format 10): its periodic ticks, side effects and ends replay the same,
/// from the file too.
#[test]
fn a_recording_with_running_buffs_replays() {
    let content: Arc<Content> = synthetic_content();
    let mut sim = Simulator::with_game(Arc::clone(&content), SimConfig::default()).unwrap();
    sim.store_mut().insert(character(1, 2, 14, 8));
    let _one = sim.enter(login(1)).unwrap();
    let operator = shard::CommandCaller::Operator;
    for args in [
        "card=3 player=Hero1",
        "card=6 player=Hero1",
        "card=2 player=Hero1",
        "card=4 monster=1 player=Hero1",
    ] {
        let answer = sim.command(CH1, "buff.apply", args, operator).unwrap().unwrap();
        assert!(answer.contains("landed"), "{args}: {answer}");
    }
    sim.advance(1_000).unwrap();
    sim.start_recording(CH1).unwrap().unwrap();
    sim.advance(12_000).unwrap();
    let recording = sim.stop_recording(CH1).unwrap().unwrap();
    let player = recording.snapshot.players.first().expect("the hero");
    let cards: Vec<u16> = player.effects.iter().map(|buff| buff.card.get()).collect();
    assert_eq!(cards, [3, 6, 2]);
    let buffed: usize = recording
        .snapshot
        .instances
        .iter()
        .map(|instance| instance.population.effects.len())
        .sum();
    assert_eq!(buffed, 1, "the monster's buff");
    let read = Recording::from_text(&recording.to_text()).unwrap();
    assert_eq!(read, recording);
    replay(&read, content).unwrap();
}

/// Companions in a recording (format 12): a hero whose team stands on the map and whose send back bar runs when the
/// recording starts, another entering with its companions while it records; their orders, the send back and a map
/// change replay, through the file too.
#[test]
fn a_recording_with_companions_replays() {
    use world::{Companion, CompanionRef};
    let content: Arc<Content> = synthetic_content();
    let registry = Arc::new(testkit::replay::server_registry().unwrap());
    let mut sim = Simulator::new(Arc::clone(&content), registry, &SimConfig::default());
    let mate = |at, vnum, name: Option<&str>, in_team| {
        let vnum = ids::MonsterVnum::new(vnum);
        Companion::new(at, vnum, 1, 0, 1000, (100, 50), name.map(Into::into), in_team, 0)
    };
    let team = || {
        vec![
            mate(CompanionRef::partner(0), 30, None, true),
            mate(CompanionRef::pet(0), 1, Some("Rex"), true),
            mate(CompanionRef::pet(3), 1, None, false),
        ]
    };
    for (n, x) in [(1, 5), (2, 9)] {
        let mut hero = character(n, 1, x, 5);
        hero.level = 10;
        hero.progress.companions = team();
        sim.store_mut().insert(hero);
    }
    let one = sim.enter(login(1)).unwrap();
    let world = sim.shard_of(CH1).unwrap().world();
    let pet = world
        .player(world.player_by_character(CharacterId::new(1)).unwrap())
        .and_then(|p| p.companions()?.get(CompanionRef::pet(0))?.mate())
        .and_then(|key| world.mate(key))
        .map(|mate| mate.client_id().get())
        .unwrap();
    sim.send(one, &[&format!("n_run 4 5 3 {pet}")]).unwrap();
    sim.advance(1_000).unwrap();

    sim.start_recording(CH1).unwrap().unwrap();
    let _two = sim.enter(login(2)).unwrap();
    sim.send(one, &[&format!("ptctl 1 1 {pet} 7 7"), &format!("rest 1 2 {pet}")])
        .unwrap();
    sim.advance(2_000).unwrap();
    sim.send(one, &[&format!("n_run 4 6 3 {pet}")]).unwrap();
    let operator = shard::CommandCaller::Operator;
    sim.command(CH1, "player.teleport", "map=2 x=14 y=8 player=Hero1", operator)
        .unwrap()
        .unwrap();
    sim.advance(1_000).unwrap();
    let recording = sim.stop_recording(CH1).unwrap().unwrap();
    let hero = recording.snapshot.players.first().expect("Hero1");
    // HP and MP aside: a team member below its maxima regenerates (task 6.6).
    let shape = |all: &[game_api::Companion]| {
        all.iter()
            .map(|c| {
                (
                    c.at(),
                    c.vnum,
                    c.level,
                    c.xp,
                    c.loyalty,
                    c.name.clone(),
                    c.in_team,
                    c.skin,
                )
            })
            .collect::<Vec<_>>()
    };
    assert_eq!(shape(&hero.companions), shape(&team()));
    assert!(hero.team_delay.is_some(), "the bar runs");
    let mates: usize = recording
        .snapshot
        .instances
        .iter()
        .map(|instance| instance.population.mates.len())
        .sum();
    assert_eq!(mates, 2);
    let read = Recording::from_text(&recording.to_text()).unwrap();
    assert_eq!(read, recording);
    let replayed = replay(&read, content).unwrap();
    assert!(replayed.packets > 10, "{} packets", replayed.packets);
}
