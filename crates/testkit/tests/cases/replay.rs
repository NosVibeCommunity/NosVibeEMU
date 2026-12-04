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
use testkit::harness::{WorldServer, synthetic_content, test_config};
use testkit::replay::{ReplayFileError, replay, replay_file};
use testkit::sim::{Login, SimConfig, Simulator};

const CH1: ChannelId = ChannelId::new(1);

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

/// The world with the server's systems and commands, recording into `recordings`.
struct World {
    server: WorldServer,
    control: Arc<Control>,
}

impl World {
    async fn start(repos: Repositories, recordings: &Path) -> Self {
        let registry = Arc::new(testkit::replay::server_registry().unwrap());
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
        .ok(
            "player.teleport",
            json!({ "player": "aliceHero", "map": 1, "x": 3, "y": 1 }),
        )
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
    world.server.runtime.advance_clock(400_000).unwrap();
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
    let replayed = replay_file(&path, synthetic_content()).unwrap();
    assert!(replayed.packets > 10, "{} packets", replayed.packets);
    assert!(replayed.recording.events.iter().any(|event| matches!(
        event,
        testkit::replay::Event::Message {
            message: shard::Inbound::Command { .. },
            ..
        }
    )));

    // Edited, it fails at the first difference.
    let text = std::fs::read_to_string(&path).unwrap();
    let edited = dir.join("edited.nvrec");
    let command = text
        .lines()
        .find(|line| line.contains("name=player.teleport") && line.contains("aliceHero"))
        .unwrap_or_else(|| panic!("{text}"));
    assert!(command.contains("x=3"), "{command}");
    std::fs::write(&edited, text.replacen(command, &command.replace("x=3", "x=4"), 1)).unwrap();
    assert!(matches!(
        replay_file(&edited, synthetic_content()),
        Err(ReplayFileError::Replay(shard::record::ReplayError::Diverged(_)))
    ));
    drop((alice, carol));
    world.server.stop().await;
    let _ = std::fs::remove_dir_all(dir);
}
