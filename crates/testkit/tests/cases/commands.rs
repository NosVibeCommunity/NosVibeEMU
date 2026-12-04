//! The commands on the real world's runtime (`docs/spec/toolkit/commands.md`): the operator's front end (what MCP and
//! `server control` call) and the in-game `$` lines, with `game`'s systems and the world's commands, as the server
//! registers them. The MCP transport and the argument rules are `control`'s own tests.

use crate::support::{CLOSE_WAIT, both, on_memory};
use control::{CallError, CommandsBuilder, Control, Mode};
use game_api::CommandError;
use packets::world::map::MapArrival;
use persistence::{AccountStatus, Repositories, Role};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::time::Duration;
use testkit::client::{self, ChannelClient};
use testkit::harness::{WorldServer, test_config};

#[test]
fn the_operator_sees_the_world() {
    on_memory(the_operator_sees_the_world_case);
}

#[test]
fn a_teleport_moves_the_player_on_its_map_and_to_another() {
    on_memory(a_teleport_moves_the_player_on_its_map_and_to_another_case);
}

#[test]
fn a_game_master_runs_commands_in_game_and_a_player_gets_nothing() {
    on_memory(a_game_master_runs_commands_in_game_and_a_player_gets_nothing_case);
}

#[test]
fn packets_are_captured_injected_and_waited_for() {
    on_memory(packets_are_captured_injected_and_waited_for_case);
}

#[test]
fn the_clock_is_frozen_advanced_and_resumed() {
    on_memory(the_clock_is_frozen_advanced_and_resumed_case);
}

#[test]
fn metrics_and_memory_report_every_shard() {
    on_memory(metrics_and_memory_report_every_shard_case);
}

/// The world with every system and the world's commands, and the command front end on it (development: every
/// command), serving the `$` lines.
struct World {
    server: WorldServer,
    control: Arc<Control>,
}

impl World {
    async fn start(repos: Repositories) -> Self {
        let mut registry = game::builder();
        registry.add(runtime::WORLD_COMMANDS, runtime::register_world_commands);
        let registry = Arc::new(registry.build().unwrap());
        let mut config = test_config();
        config.creation_cooldown = Duration::ZERO;
        let world = WorldServer::world_config(&config);
        let server = WorldServer::start(config, repos, Arc::clone(&registry), &world)
            .await
            .expect("binding loopback ports");
        let mut commands = CommandsBuilder::new(Mode::Development);
        commands.shard_commands(&registry);
        server.runtime.register_commands(&mut commands);
        let control = Arc::new(Control::new(commands.build().unwrap(), server.runtime.dispatch()));
        tokio::spawn(control::game::serve_game_lines(
            Arc::clone(&control),
            server.runtime.game_commands(),
        ));
        Self { server, control }
    }

    /// `name`'s character in the world on channel 1 (`<name>Hero`), its map joined, its account with `role`.
    async fn enter(&self, name: &str, role: Role) -> ChannelClient {
        self.server
            .server
            .account_with(name, "secret", role, AccountStatus::Active)
            .await;
        let mut client = self.server.in_world(name, "secret", 1).await.unwrap();
        client.wait_for("c_map", CLOSE_WAIT).await.unwrap();
        client
    }

    async fn call(&self, command: &str, args: Value) -> Result<Value, CallError> {
        let Value::Object(args) = args else {
            panic!("arguments are an object")
        };
        let answer = self.control.call_json(command, &args).await?;
        Ok(serde_json::from_str(&answer).unwrap())
    }

    async fn ok(&self, command: &str, args: Value) -> Value {
        self.call(command, args)
            .await
            .unwrap_or_else(|e| panic!("{command}: {e}"))
    }

    async fn stop(self) {
        self.server.stop().await;
    }
}

fn no_args() -> Value {
    Value::Object(Map::new())
}

/// A `say` line of a command's answer: its colour and text.
fn answer_of(line: &str) -> (u8, String) {
    // say 1 <character> <colour> <text>
    let mut words = line.splitn(5, ' ');
    assert_eq!(words.next(), Some("say"), "{line}");
    let (_, _) = (words.next(), words.next());
    let color = words.next().unwrap().parse().unwrap();
    (color, words.next().unwrap_or("").to_owned())
}

const GREEN: u8 = 12;
const RED: u8 = 11;

async fn the_operator_sees_the_world_case(repos: Repositories) {
    let world = World::start(repos).await;
    let _alice = world.enter("alice", Role::Player).await;

    let players = world.ok("players.list", no_args()).await;
    let [player] = players.as_array().unwrap().as_slice() else {
        panic!("{players}")
    };
    assert_eq!(
        (&player["name"], &player["map"], &player["channel"]),
        (&json!("aliceHero"), &json!(1), &json!(1))
    );
    // The tool name and the dotted name are the same command; aliases are the `$` line's.
    assert_eq!(world.ok("players_list", no_args()).await, players);
    assert!(matches!(
        world.call("players", no_args()).await,
        Err(CallError::Unknown)
    ));

    // Names are found without regard to case.
    let inspected = world.ok("player.inspect", json!({ "player": "ALICEHERO" })).await;
    assert_eq!(inspected["character"], player["character"]);
    assert_eq!(inspected["save"]["dirty"], json!(true));
    assert!(matches!(
        world.call("player.inspect", json!({ "player": "nobody" })).await,
        Err(CallError::Command(CommandError::NotFound("player")))
    ));

    let sessions = world.ok("sessions.list", no_args()).await;
    let [session] = sessions.as_array().unwrap().as_slice() else {
        panic!("{sessions}")
    };
    assert_eq!(
        (&session["name"], &session["state"], &session["captured"]),
        (&json!("aliceHero"), &json!("in_world"), &json!(false))
    );
    assert_eq!(session["session"], player["session"]);

    let maps = world.ok("maps.list", no_args()).await;
    let [instance] = maps.as_array().unwrap().as_slice() else {
        panic!("{maps}")
    };
    assert_eq!(
        (&instance["map"], &instance["players"], &instance["state"]),
        (&json!(1), &json!(1), &json!("active"))
    );
    assert_eq!(world.ok("maps.list", json!({ "map": 2 })).await, json!([]));

    // The synthetic town: 24 by 14, two portals (`synthetic-content/maps`, `portals`).
    let town = world.ok("map.inspect", json!({ "map": 1 })).await;
    assert_eq!((&town["width"], &town["height"]), (&json!(24), &json!(14)));
    assert_eq!(town["portals"].as_array().unwrap().len(), 2);
    assert_eq!(town["portals"][0]["to_map"], json!(2));
    assert_eq!(town["instances"][0]["instance"], instance["instance"]);
    assert!(matches!(
        world.call("map.inspect", json!({ "map": 999 })).await,
        Err(CallError::Command(CommandError::NotFound("map")))
    ));
    world.stop().await;
}

async fn a_teleport_moves_the_player_on_its_map_and_to_another_case(repos: Repositories) {
    let world = World::start(repos).await;
    let mut alice = world.enter("alice", Role::Player).await;

    // Its own map: `tp` to the map (reference server: teleport on a map).
    let moved = world
        .ok(
            "player.teleport",
            json!({ "player": "aliceHero", "map": 1, "x": 3, "y": 1 }),
        )
        .await;
    assert_eq!(moved["changed_map"], json!(false));
    let tp = alice.wait_for("tp", CLOSE_WAIT).await.unwrap();
    assert!(tp.ends_with(" 3 1 0"), "{tp}");
    let players = world.ok("players.list", no_args()).await;
    assert_eq!((&players[0]["x"], &players[0]["y"]), (&json!(3), &json!(1)));

    // A wall: refused, nothing moves.
    assert!(matches!(
        world
            .call(
                "player.teleport",
                json!({ "player": "aliceHero", "map": 1, "x": 0, "y": 0 })
            )
            .await,
        Err(CallError::Command(CommandError::Refused(_)))
    ));
    // x without y.
    assert!(matches!(
        world
            .call("player.teleport", json!({ "player": "aliceHero", "map": 1, "x": 3 }))
            .await,
        Err(CallError::Command(CommandError::Usage(_)))
    ));

    // Another map: the map change, with the map join.
    let moved = world
        .ok(
            "player.teleport",
            json!({ "player": "aliceHero", "map": 2, "x": 3, "y": 10 }),
        )
        .await;
    assert_eq!(moved["changed_map"], json!(true));
    let at: MapArrival = client::decode(&alice.wait_for("at", CLOSE_WAIT).await.unwrap()).unwrap();
    assert_eq!((at.map.get(), at.x, at.y), (2, 3, 10));
    world.stop().await;
}

async fn a_game_master_runs_commands_in_game_and_a_player_gets_nothing_case(repos: Repositories) {
    let world = World::start(repos).await;
    let mut gm = world.enter("gm", Role::GameMaster).await;
    let mut bob = world.enter("bob", Role::Player).await;

    gm.send("$players").await.unwrap();
    let (color, text) = answer_of(&gm.wait_for("say", CLOSE_WAIT).await.unwrap());
    assert_eq!(color, GREEN);
    // The first chat line of the answer (120 characters).
    assert!(
        text.starts_with(r#"[{"account":1,"#) && text.contains("gmHero"),
        "{text}"
    );

    // Words by position; the player left out is the caller (`$tp <map> <x> <y>`, reference server: teleport).
    gm.send("$tp 1 3 1").await.unwrap();
    assert!(gm.wait_for("tp", CLOSE_WAIT).await.unwrap().ends_with(" 3 1 0"));
    let (color, _) = answer_of(&gm.wait_for("say", CLOSE_WAIT).await.unwrap());
    assert_eq!(color, GREEN);
    // Another player by name, last.
    gm.send("$tp 1 5 1 bobHero").await.unwrap();
    // (Bob saw the game master's own `tp` first: the map sees every teleport on it.)
    let tp = loop {
        let tp = bob.wait_for("tp", CLOSE_WAIT).await.unwrap();
        if !tp.ends_with(" 3 1 0") {
            break tp;
        }
    };
    assert!(tp.ends_with(" 5 1 0"), "{tp}");
    let (color, text) = answer_of(&gm.wait_for("say", CLOSE_WAIT).await.unwrap());
    assert_eq!(color, GREEN, "{text}");

    // An error is red.
    gm.send("$tp 1 0 0").await.unwrap();
    let (color, text) = answer_of(&gm.wait_for("say", CLOSE_WAIT).await.unwrap());
    assert_eq!(color, RED);
    assert!(text.starts_with("player.teleport: "), "{text}");

    // A player below the command's role gets nothing; an unknown command gets a red line (reference server: command
    // handler).
    bob.send("$players").await.unwrap();
    bob.send("$nosuch").await.unwrap();
    let (color, text) = answer_of(&bob.wait_for("say", CLOSE_WAIT).await.unwrap());
    assert_eq!((color, text.as_str()), (RED, "nosuch: no such command"));
    world.stop().await;
}

async fn packets_are_captured_injected_and_waited_for_case(repos: Repositories) {
    let world = World::start(repos).await;
    let mut alice = world.enter("alice", Role::GameMaster).await;
    let player = || json!({ "player": "aliceHero" });

    // Nothing captured yet.
    assert!(matches!(
        world.call("packets.capture", player()).await,
        Err(CallError::Command(CommandError::Refused(_)))
    ));
    let started = world
        .ok("packets.capture", json!({ "player": "aliceHero", "action": "start" }))
        .await;
    assert_eq!(started["last"], json!(0));

    // Out: straight to the client, and captured.
    world
        .ok(
            "packets.inject",
            json!({ "player": "aliceHero", "direction": "out", "line": "msg 0 hello there" }),
        )
        .await;
    assert_eq!(alice.wait_for("msg", CLOSE_WAIT).await.unwrap(), "msg 0 hello there");
    // In: as if the client had sent it (a `$` line, answered in the chat).
    world
        .ok(
            "packets.inject",
            json!({ "player": "aliceHero", "direction": "in", "line": "$players" }),
        )
        .await;
    let (color, _) = answer_of(&alice.wait_for("say", CLOSE_WAIT).await.unwrap());
    assert_eq!(color, GREEN);
    let read = world.ok("packets.capture", player()).await;
    let lines: Vec<(&str, &str)> = read["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| (line["direction"].as_str().unwrap(), line["line"].as_str().unwrap()))
        .collect();
    assert_eq!(&lines[..2], [("out", "msg 0 hello there"), ("in", "$players")]);
    assert!(lines[2].1.starts_with("say "), "{lines:?}");
    let last = read["last"].as_u64().unwrap();
    assert!(
        world
            .ok("packets.capture", json!({ "player": "aliceHero", "after": last }))
            .await["lines"]
            .as_array()
            .unwrap()
            .is_empty()
    );

    // A wait sees a packet sent after it started; with `after`, one already captured.
    let (waited, _) = both(
        world.call(
            "wait.packet",
            json!({ "player": "aliceHero", "header": "tp", "timeout_ms": 30_000 }),
        ),
        async {
            // Sent once the wait is in place: the capture's numbering shows it.
            tokio::time::sleep(Duration::from_millis(50)).await;
            world
                .ok(
                    "player.teleport",
                    json!({ "player": "aliceHero", "map": 1, "x": 3, "y": 1 }),
                )
                .await
        },
    )
    .await;
    let waited = waited.unwrap();
    assert!(waited["line"].as_str().unwrap().ends_with(" 3 1 0"), "{waited}");
    assert!(waited["seq"].as_u64().unwrap() > last);
    let again = world
        .ok(
            "wait.packet",
            json!({ "player": "aliceHero", "header": "msg", "after": 0 }),
        )
        .await;
    assert_eq!(again["seq"], json!(1));
    assert!(matches!(
        world
            .call(
                "wait.packet",
                json!({ "player": "aliceHero", "header": "nothing", "timeout_ms": 10 })
            )
            .await,
        Err(CallError::Command(CommandError::Refused(_)))
    ));

    let stopped = world
        .ok("packets.capture", json!({ "player": "aliceHero", "action": "stop" }))
        .await;
    assert_eq!(stopped["stopped"], json!(true));
    world.stop().await;
}

async fn the_clock_is_frozen_advanced_and_resumed_case(repos: Repositories) {
    let world = World::start(repos).await;
    let now = world.server.runtime.now().as_millis();
    // The test world's clock is manual: it moves only by hand.
    let moved = world.ok("time.advance", json!({ "ms": 1500 })).await;
    assert_eq!(moved["now_ms"], json!(now + 1500));
    assert_eq!(world.server.runtime.now().as_millis(), now + 1500);

    let running = world.ok("time.freeze", json!({ "state": "off" })).await;
    assert_eq!(running["frozen"], json!(false));
    assert!(matches!(
        world.call("time.advance", json!({ "ms": 1 })).await,
        Err(CallError::Command(CommandError::Refused(_)))
    ));
    let frozen = world.ok("time.freeze", no_args()).await;
    assert!(frozen["now_ms"].as_u64().unwrap() >= now + 1500);
    assert_eq!(world.server.runtime.clock_mode(), runtime::ClockMode::Manual);
    assert!(matches!(
        world.call("time.advance", json!({ "ms": 86_400_001 })).await,
        Err(CallError::Command(CommandError::Usage(_)))
    ));
    world.stop().await;
}

/// `metrics`, `metrics.reset` and `memory` (`docs/spec/toolkit/budgets.md`): the step times of each shard thread, the
/// shard's counters, and its world's estimators.
async fn metrics_and_memory_report_every_shard_case(repos: Repositories) {
    let world = World::start(repos).await;
    let mut alice = world.enter("alice", Role::Player).await;
    // A line no system handles reaches the shard all the same.
    alice.send("nothing_handles_this 1").await.unwrap();
    // The shards' answers are ordered after the line: the command waits behind it in the shard's inbox.
    let mut shard = Value::Null;
    for _ in 0..100 {
        let metrics = world.ok("metrics", no_args()).await;
        let shards = metrics["shards"].as_array().unwrap();
        assert_eq!(shards.len(), 2, "one shard per channel: {metrics}");
        shard = shards[0].clone();
        if shard["unknown_packets"] == json!(1) {
            break;
        }
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert_eq!(shard["unknown_packets"], json!(1), "{shard}");
    assert_eq!((&shard["shard"], &shard["channels"]), (&json!(0), &json!([1])));
    assert_eq!(shard["players"], json!(1));
    let steps = &shard["steps"];
    assert!(steps["count"].as_u64().unwrap() >= 2, "{steps}");
    assert!(steps["p50_ns"].as_u64().unwrap() <= steps["max_ns"].as_u64().unwrap());
    assert!(shard["messages"].as_u64().unwrap() >= 2);

    world.ok("metrics.reset", no_args()).await;
    let reset = world.ok("metrics", no_args()).await;
    // The reset itself and this call ran on the threads since: at most these few steps.
    let after = &reset["shards"][0];
    assert!(after["steps"]["count"].as_u64().unwrap() <= 2, "{after}");
    // The shard's own counters are not the thread's: they stay.
    assert_eq!(after["unknown_packets"], json!(1));

    let memory = world.ok("memory", no_args()).await;
    assert_eq!(memory["content"]["maps"], json!(4), "{memory}");
    assert!(memory["content"]["grid_bytes"].as_u64().unwrap() > 0);
    let shard = &memory["shards"][0];
    assert_eq!(shard["players"], json!(1));
    let player = shard["largest_player_bytes"].as_u64().unwrap();
    assert!(player > 0 && player <= 1024, "{shard}");
    assert!(shard["world_heap_bytes"].as_u64().unwrap() > 0);
    // This test binary installs the counting allocator (`tests/main.rs`).
    assert_eq!(memory["allocator"]["installed"], json!(true));
    assert!(memory["allocator"]["live_bytes"].as_i64().unwrap() > 0);
    assert_eq!(memory["shards"][1]["players"], json!(0));
    world.stop().await;
}
