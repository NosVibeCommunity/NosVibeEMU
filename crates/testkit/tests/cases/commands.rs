//! The commands on the real world's runtime (`docs/spec/toolkit/commands.md`): the operator's front end (what MCP and
//! `server control` call) and the in-game `$` lines, with `game`'s systems and the world's commands, as the server
//! registers them. The MCP transport and the argument rules are `control`'s own tests.

use crate::support::{CLOSE_WAIT, both, on_memory};
use control::{CallError, CommandsBuilder, Control, Mode};
use game_api::{
    Access, ChatForm, CommandError, CommandSpec, Event, EventKind, Param, ParamKind, Reach, Registrar, Role as GameRole,
};
use packets::world::map::MapArrival;
use persistence::{AccountStatus, Repositories, Role};
use serde_json::{Map, Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::task::{Context, Poll, Waker};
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
fn an_invisible_game_master_teleports_unseen() {
    on_memory(an_invisible_game_master_teleports_unseen_case);
}

#[test]
fn a_game_master_runs_commands_in_game_and_a_player_gets_nothing() {
    on_memory(a_game_master_runs_commands_in_game_and_a_player_gets_nothing_case);
}

#[test]
fn a_sessions_burst_of_lines_takes_only_its_own_places() {
    on_memory(a_sessions_burst_of_lines_takes_only_its_own_places_case);
}

#[test]
fn packets_are_captured_injected_and_waited_for() {
    on_memory(packets_are_captured_injected_and_waited_for_case);
}

#[test]
fn a_capture_keeps_only_what_reached_the_connection() {
    on_memory(a_capture_keeps_only_what_reached_the_connection_case);
}

#[test]
fn the_front_end_ends_when_the_runtime_is_dropped() {
    on_memory(the_front_end_ends_when_the_runtime_is_dropped_case);
}

#[test]
fn the_clock_is_frozen_advanced_and_resumed() {
    on_memory(the_clock_is_frozen_advanced_and_resumed_case);
}

#[test]
fn metrics_and_memory_report_every_shard() {
    on_memory(metrics_and_memory_report_every_shard_case);
}

#[test]
fn an_injected_lines_answer_follows_its_refusal() {
    on_memory(an_injected_lines_answer_follows_its_refusal_case);
}

#[test]
fn an_advance_that_never_settles_is_answered() {
    on_memory(an_advance_that_never_settles_is_answered_case);
}

#[test]
fn a_channel_move_is_captured_and_answered_after_its_packets() {
    on_memory(a_channel_move_is_captured_and_answered_after_its_packets_case);
}

#[test]
fn a_game_masters_own_move_is_answered_in_the_chat_before_mz() {
    on_memory(a_game_masters_own_move_is_answered_in_the_chat_before_mz_case);
}

#[test]
fn the_ends_of_a_marked_characters_map_joins_are_marked() {
    on_memory(the_ends_of_a_marked_characters_map_joins_are_marked_case);
}

#[test]
fn two_game_masters_on_two_shards_move_at_once() {
    on_memory(two_game_masters_on_two_shards_move_at_once_case);
}

#[test]
fn a_movers_line_waiting_for_a_front_end_slot_does_not_hold_the_move() {
    on_memory(a_movers_line_waiting_for_a_front_end_slot_does_not_hold_the_move_case);
}

#[test]
fn a_movers_slow_wait_holds_neither_the_move_nor_other_answers() {
    on_memory(a_movers_slow_wait_holds_neither_the_move_nor_other_answers_case);
}

/// The world with every system and the world's commands, and the command front end on it (development: every
/// command), serving the `$` lines.
struct World {
    server: WorldServer,
    control: Arc<Control>,
    /// The in-game front end's task.
    lines: tokio::task::JoinHandle<()>,
}

impl World {
    async fn start(repos: Repositories) -> Self {
        Self::start_with(repos, |_| {}).await
    }

    /// The same, with the lobby's configuration changed by `adjust`.
    async fn start_with(repos: Repositories, adjust: impl FnOnce(&mut lobby::LobbyConfig)) -> Self {
        let mut registry = game::builder();
        registry.add(runtime::WORLD_COMMANDS, runtime::register_world_commands);
        registry.add("test-commands", test_commands);
        let registry = Arc::new(registry.build().unwrap());
        let mut config = test_config();
        config.creation_cooldown = Duration::ZERO;
        adjust(&mut config);
        let world = WorldServer::world_config(&config);
        let server = WorldServer::start(config, repos, Arc::clone(&registry), &world)
            .await
            .expect("binding loopback ports");
        let mut commands = CommandsBuilder::new(Mode::Development);
        commands.shard_commands(&registry);
        server.runtime.register_commands(&mut commands);
        let control = Arc::new(Control::new(commands.build().unwrap(), server.runtime.dispatch()));
        let lines = tokio::spawn(control::game::serve_game_lines(
            Arc::clone(&control),
            server.runtime.game_commands(),
        ));
        Self { server, control, lines }
    }

    /// `name`'s character in the world on channel 1 (`<name>Hero`), its map joined, its account with `role`.
    async fn enter(&self, name: &str, role: Role) -> ChannelClient {
        self.enter_on(name, role, 1).await
    }

    /// The same on `channel`.
    async fn enter_on(&self, name: &str, role: Role, channel: u8) -> ChannelClient {
        let mut client = self.enter_to_map(name, role, channel).await;
        // The entry ends with the friend lists the realm sends (task 8.3: `finit`, then `blinit`).
        client.wait_for("blinit", CLOSE_WAIT).await.unwrap();
        client
    }

    /// The same, read only up to `c_map` (the friend lists still to come).
    async fn enter_to_map(&self, name: &str, role: Role, channel: u8) -> ChannelClient {
        self.server
            .server
            .account_with(name, "secret", role, AccountStatus::Active)
            .await;
        let mut client = self.server.in_world(name, "secret", channel).await.unwrap();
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

    /// Stops the world; the in-game front end's task ends with it (council G22: the runtime lets its queue go, so
    /// nothing keeps the front end, and through its commands the runtime, alive).
    async fn stop(self) {
        self.server.stop().await;
        tokio::time::timeout(CLOSE_WAIT, self.lines)
            .await
            .expect("the front end's task ends with the runtime")
            .unwrap();
    }
}

/// While set, joining the field (map 2) breaks: a subscriber of `JoinedMap` panics there, and the shard moves the
/// player to the safe place (`runtime.md` §6, "Faults").
static BROKEN_FIELD: AtomicBool = AtomicBool::new(false);

/// While set, the `test.spin` timer schedules itself again at no delay: work that is due for ever (council L5).
static SPINNING: AtomicBool = AtomicBool::new(false);

/// The `test.spin` timer: again at no delay while [`SPINNING`] is set.
fn spin(ctx: &mut game_api::Ctx<'_>, target: game_api::TimerTarget, data: u64) {
    if SPINNING.load(Ordering::Relaxed) {
        ctx.schedule(
            0,
            game_api::SystemTimer {
                handler: spin,
                target,
                data,
            },
        );
    }
}

/// While set, joining the safe room's (map 4) base instance breaks, and only it: fault recovery puts the player on a
/// staging instance of the safe room, at the safe cell, which joins (council L3).
static BROKEN_SAFE_BASE: AtomicBool = AtomicBool::new(false);

/// `test.invisible <player>`: makes a player an invisible game master (the game master commands that set it are not
/// built yet). `test.flood <player> <bytes>`: writes a `flood` line of that many bytes to the player in the step.
fn test_commands(r: &mut Registrar<'_>) {
    r.on(EventKind::JoinedMap, |ctx, event| {
        let Event::JoinedMap { player } = *event else { return };
        let on_field = ctx
            .player(player)
            .and_then(|p| p.location())
            .is_some_and(|at| at.map.get() == 2);
        assert!(
            !(on_field && BROKEN_FIELD.load(Ordering::Relaxed)),
            "the field's join broke"
        );
        let on_safe_base = ctx.player(player).is_some_and(|p| {
            p.location().is_some_and(|at| {
                at.map.get() == 4 && ctx.world().base_instance(p.channel(), at.map) == Some(at.instance)
            })
        });
        assert!(
            !(on_safe_base && BROKEN_SAFE_BASE.load(Ordering::Relaxed)),
            "the safe room's join broke"
        );
    });
    r.command(CommandSpec {
        name: "test.flood",
        aliases: &[],
        summary: "writes a long line to a player",
        params: const {
            &[
                Param::required("player", ParamKind::Player, "the character's name"),
                Param::required("bytes", ParamKind::Integer, "the line's length"),
            ]
        },
        access: Access {
            role: GameRole::Administrator,
            changes_state: false,
        },
        reach: Reach::Find,
        chat: ChatForm::Generic,
        handler: |ctx, call| {
            let args = call.args();
            let usage = |_| CommandError::Usage("test.flood <player> <bytes>");
            let name = args.required("player").map_err(usage)?;
            let bytes = args.required_number::<usize>("bytes").map_err(usage)?;
            let key = ctx
                .world()
                .players()
                .find(|(_, p)| p.name.eq_ignore_ascii_case(name))
                .map(|(key, _)| key)
                .ok_or(CommandError::NotFound("player"))?;
            let line = format!("flood {}", "x".repeat(bytes));
            ctx.send_text(key, &line);
            Ok("true".into())
        },
    });
    r.command(CommandSpec {
        name: "test.spin",
        aliases: &[],
        summary: "starts a timer that schedules itself at no delay while the test lets it",
        params: const { &[Param::required("player", ParamKind::Player, "a player of the shard")] },
        access: Access {
            role: GameRole::Administrator,
            changes_state: true,
        },
        reach: Reach::Find,
        chat: ChatForm::Generic,
        handler: |ctx, call| {
            let name = call
                .args()
                .required("player")
                .map_err(|_| CommandError::Usage("test.spin <player>"))?;
            if !ctx.world().players().any(|(_, p)| p.name.eq_ignore_ascii_case(name)) {
                return Err(CommandError::NotFound("player"));
            }
            ctx.schedule(
                0,
                game_api::SystemTimer {
                    handler: spin,
                    target: game_api::TimerTarget::Shard,
                    data: 0,
                },
            );
            Ok("true".into())
        },
    });
    r.command(CommandSpec {
        name: "test.invisible",
        aliases: &[],
        summary: "makes a player invisible",
        params: const { &[Param::required("player", ParamKind::Player, "the character's name")] },
        access: Access {
            role: GameRole::Administrator,
            changes_state: true,
        },
        reach: Reach::Find,
        chat: ChatForm::Generic,
        handler: |ctx, call| {
            let args = call.args();
            let name = args
                .required("player")
                .map_err(|_| CommandError::Usage("test.invisible <player>"))?;
            let key = ctx
                .world()
                .players()
                .find(|(_, p)| p.name.eq_ignore_ascii_case(name))
                .map(|(key, _)| key)
                .ok_or(CommandError::NotFound("player"))?;
            if let Some(player) = ctx.player_mut(key) {
                player.flags.invisible = true;
            }
            Ok("true".into())
        },
    });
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
    let teleport = |args: Value| world.call("player.teleport", args);

    // `<x> <y>`: on its own map, `tp` to the map (reference server: teleport on a map).
    let moved = world
        .ok("player.teleport", json!({ "player": "aliceHero", "x": 3, "y": 1 }))
        .await;
    assert_eq!(
        moved,
        json!({ "player": "aliceHero", "map": 1, "x": 3, "y": 1, "changed_map": false })
    );
    let tp = alice.wait_for("tp", CLOSE_WAIT).await.unwrap();
    assert!(tp.ends_with(" 3 1 0"), "{tp}");
    let players = world.ok("players.list", no_args()).await;
    assert_eq!((&players[0]["x"], &players[0]["y"]), (&json!(3), &json!(1)));
    // `map` and `x` without `y`: the `$tp <x> <y>` form, placed on them by position.
    let moved = world
        .ok("player.teleport", json!({ "player": "aliceHero", "map": 1, "x": 3 }))
        .await;
    assert_eq!(
        (&moved["x"], &moved["y"], &moved["changed_map"]),
        (&json!(1), &json!(3), &json!(false))
    );
    assert!(alice.wait_for("tp", CLOSE_WAIT).await.unwrap().ends_with(" 1 3 0"));

    // A wall: refused, nothing moves.
    assert!(matches!(
        teleport(json!({ "player": "aliceHero", "x": 0, "y": 0 })).await,
        Err(CallError::Command(CommandError::Refused(_)))
    ));
    // No destination, or y without x.
    for args in [
        json!({ "player": "aliceHero" }),
        json!({ "player": "aliceHero", "map": 1, "y": 3 }),
    ] {
        assert!(matches!(
            teleport(args).await,
            Err(CallError::Command(CommandError::Usage(_)))
        ));
    }
    // Council G19: a map that does not exist is the player's shard's answer, not "player not found" (the other
    // shard's).
    assert!(matches!(
        teleport(json!({ "player": "aliceHero", "map": 999 })).await,
        Err(CallError::Command(CommandError::Refused("no such map")))
    ));
    assert!(matches!(
        teleport(json!({ "player": "nobody", "map": 1 })).await,
        Err(CallError::Command(CommandError::NotFound("player")))
    ));

    // `<map> <x> <y>`: the map change, with the map join, even to its own map (reference server: `tp` with a map
    // and a cell).
    let moved = world
        .ok(
            "player.teleport",
            json!({ "player": "aliceHero", "map": 1, "x": 5, "y": 1 }),
        )
        .await;
    assert_eq!(moved["changed_map"], json!(true));
    let at: MapArrival = client::decode(&alice.wait_for("at", CLOSE_WAIT).await.unwrap()).unwrap();
    assert_eq!((at.map.get(), at.x, at.y), (1, 5, 1));

    // Another map.
    let moved = world
        .ok(
            "player.teleport",
            json!({ "player": "aliceHero", "map": 2, "x": 3, "y": 10 }),
        )
        .await;
    assert_eq!(moved["changed_map"], json!(true));
    let at: MapArrival = client::decode(&alice.wait_for("at", CLOSE_WAIT).await.unwrap()).unwrap();
    assert_eq!((at.map.get(), at.x, at.y), (2, 3, 10));

    // Council G7: `<map>` alone: a random cell, settled before the map change, is where the answer says the player is.
    let moved = world
        .ok("player.teleport", json!({ "player": "aliceHero", "map": 1 }))
        .await;
    assert_eq!(moved["changed_map"], json!(true));
    let at: MapArrival = client::decode(&alice.wait_for("at", CLOSE_WAIT).await.unwrap()).unwrap();
    assert_eq!(
        (json!(at.map.get()), json!(at.x), json!(at.y)),
        (moved["map"].clone(), moved["x"].clone(), moved["y"].clone())
    );

    // Council J7: the join of the destination fails; the fault moves the player to the safe place (the synthetic
    // safe room, map 4, 3 3), and the answer is the failure, not the place asked for.
    BROKEN_FIELD.store(true, Ordering::Relaxed);
    let failed = teleport(json!({ "player": "aliceHero", "map": 2, "x": 3, "y": 10 })).await;
    assert!(
        matches!(failed, Err(CallError::Command(CommandError::Refused(_)))),
        "{failed:?}"
    );
    let players = world.ok("players.list", no_args()).await;
    assert_eq!(
        (&players[0]["map"], &players[0]["x"], &players[0]["y"]),
        (&json!(4), &json!(3), &json!(3))
    );
    BROKEN_FIELD.store(false, Ordering::Relaxed);

    // Council L3: a teleport to the safe place itself whose join of the base instance fails: recovery puts the player
    // on the same map and cell, on a staging instance. The answer is the failure, not the place asked for.
    world
        .ok(
            "player.teleport",
            json!({ "player": "aliceHero", "map": 1, "x": 3, "y": 1 }),
        )
        .await;
    BROKEN_SAFE_BASE.store(true, Ordering::Relaxed);
    let failed = teleport(json!({ "player": "aliceHero", "map": 4, "x": 3, "y": 3 })).await;
    BROKEN_SAFE_BASE.store(false, Ordering::Relaxed);
    assert!(
        matches!(failed, Err(CallError::Command(CommandError::Refused(_)))),
        "{failed:?}"
    );
    let players = world.ok("players.list", no_args()).await;
    assert_eq!(
        (&players[0]["map"], &players[0]["x"], &players[0]["y"]),
        (&json!(4), &json!(3), &json!(3))
    );
    world.stop().await;
}

/// Council G20, `visibility.md` §4: an invisible game master's teleport on its map is sent to it only. Bob's next
/// `tp` is his own, not the game master's.
async fn an_invisible_game_master_teleports_unseen_case(repos: Repositories) {
    let world = World::start(repos).await;
    let mut gm = world.enter("gm", Role::GameMaster).await;
    let mut bob = world.enter("bob", Role::Player).await;
    world.ok("test.invisible", json!({ "player": "gmHero" })).await;
    world
        .ok("player.teleport", json!({ "player": "gmHero", "x": 3, "y": 1 }))
        .await;
    assert!(gm.wait_for("tp", CLOSE_WAIT).await.unwrap().ends_with(" 3 1 0"));
    world
        .ok("player.teleport", json!({ "player": "bobHero", "x": 5, "y": 1 }))
        .await;
    let tp = bob.wait_for("tp", CLOSE_WAIT).await.unwrap();
    assert!(
        tp.ends_with(" 5 1 0"),
        "bob does not see the invisible game master: {tp}"
    );
    world.stop().await;
}

async fn a_game_master_runs_commands_in_game_and_a_player_gets_nothing_case(repos: Repositories) {
    let world = World::start(repos).await;
    let mut gm = world.enter("gm", Role::GameMaster).await;
    let mut bob = world.enter("bob", Role::Player).await;

    gm.send("$players").await.unwrap();
    let (color, text) = answer_of(&gm.wait_for("say", CLOSE_WAIT).await.unwrap());
    assert_eq!(color, GREEN);
    // The first chat line of the answer: the list's head (D171).
    assert_eq!(text, "2 online:");

    // Words by position; the player left out is the caller (`$tp <x> <y>`, reference server: teleport).
    gm.send("$tp 3 1").await.unwrap();
    assert!(gm.wait_for("tp", CLOSE_WAIT).await.unwrap().ends_with(" 3 1 0"));
    let (color, _) = answer_of(&gm.wait_for("say", CLOSE_WAIT).await.unwrap());
    assert_eq!(color, GREEN);
    // Another player by name, last.
    gm.send("$tp 5 1 bobHero").await.unwrap();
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
    assert!(text.starts_with("tp: "), "{text}");

    // A player below the command's role gets nothing; an unknown command gets a red line (reference server: command
    // handler).
    bob.send("$players").await.unwrap();
    bob.send("$nosuch").await.unwrap();
    let (color, text) = answer_of(&bob.wait_for("say", CLOSE_WAIT).await.unwrap());
    assert_eq!(
        (color, text.as_str()),
        (RED, "Unknown command $nosuch. $help lists yours.")
    );
    world.stop().await;
}

/// Council J2: a session has at most two `$` lines with the front end at once; its further lines are answered "too
/// many commands" while another session's line runs as usual. Two waits for a packet nobody sends hold the
/// administrator's places until they time out.
async fn a_sessions_burst_of_lines_takes_only_its_own_places_case(repos: Repositories) {
    const TOO_MANY: &str = "too many commands at once; wait for their answers";
    let world = World::start(repos).await;
    let mut admin = world.enter("admin", Role::Administrator).await;
    let mut bob = world.enter("bob", Role::Player).await;
    for _ in 0..2 {
        admin.send("$wait.packet adminHero nothing 1500").await.unwrap();
    }
    admin.send("$nosuch").await.unwrap();
    let (color, text) = answer_of(&admin.wait_for("say", CLOSE_WAIT).await.unwrap());
    assert_eq!((color, text.as_str()), (RED, TOO_MANY));
    // Another session's line is not refused.
    bob.send("$nosuch").await.unwrap();
    let (color, text) = answer_of(&bob.wait_for("say", CLOSE_WAIT).await.unwrap());
    assert_eq!(
        (color, text.as_str()),
        (RED, "Unknown command $nosuch. $help lists yours.")
    );
    // The waits answer, and the administrator's places are free again.
    for _ in 0..2 {
        let (color, text) = answer_of(&admin.wait_for("say", CLOSE_WAIT).await.unwrap());
        assert_eq!((color, text.as_str()), (RED, "wait.packet: no such packet in time"));
    }
    admin.send("$nosuch").await.unwrap();
    let (color, text) = answer_of(&admin.wait_for("say", CLOSE_WAIT).await.unwrap());
    assert_eq!(
        (color, text.as_str()),
        (RED, "Unknown command $nosuch. $help lists yours.")
    );

    // Council L6: a burst of lines beyond the session's places, in one write, is refused once per step, not once per
    // line: the rest is dropped before a refusal is encoded for it.
    for _ in 0..2 {
        admin.send("$wait.packet adminHero nothing 1500").await.unwrap();
    }
    let burst = vec!["$nosuch"; 300];
    admin.send_all(&burst).await.unwrap();
    let mut refusals = 0;
    let mut waits = 0;
    while waits < 2 {
        let (_, text) = answer_of(&admin.wait_for("say", CLOSE_WAIT).await.unwrap());
        match text.as_str() {
            TOO_MANY => refusals += 1,
            "wait.packet: no such packet in time" => waits += 1,
            other => panic!("{other}"),
        }
    }
    // At most one refusal per shard step: how many steps the burst spans depends on how the socket splits it and on
    // the machine's load (27 on a loaded CI runner), but never one refusal per line.
    assert!(
        (1..=burst.len() / 3).contains(&refusals),
        "{refusals} refusals for a burst of {} lines",
        burst.len()
    );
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
    // In: as if the client had sent it (a `$` line, answered in the chat). Council L4: the injection answers once the
    // command was answered, so the capture read right after it holds the chat answer, without waiting.
    let injected = world
        .ok(
            "packets.inject",
            json!({ "player": "aliceHero", "direction": "in", "line": "$players" }),
        )
        .await;
    assert_eq!(injected["answered"], json!(true));
    // A command above the player's role is refused in silence (as the reference server): nothing reaches the chat, so
    // the injection is not answered (PR #6 review).
    let silent = world
        .ok(
            "packets.inject",
            json!({ "player": "aliceHero", "direction": "in", "line": "$wait.packet aliceHero never 1" }),
        )
        .await;
    assert_eq!(silent["answered"], json!(false));
    let read = world.ok("packets.capture", player()).await;
    let lines: Vec<(&str, &str)> = read["lines"]
        .as_array()
        .unwrap()
        .iter()
        .map(|line| (line["direction"].as_str().unwrap(), line["line"].as_str().unwrap()))
        .collect();
    assert_eq!(&lines[..2], [("out", "msg 0 hello there"), ("in", "$players")]);
    assert!(lines[2].1.starts_with("say "), "{lines:?}");
    let (color, _) = answer_of(&alice.wait_for("say", CLOSE_WAIT).await.unwrap());
    assert_eq!(color, GREEN);
    let last = read["last"].as_u64().unwrap();
    assert!(
        world
            .ok("packets.capture", json!({ "player": "aliceHero", "after": last }))
            .await["lines"]
            .as_array()
            .unwrap()
            .is_empty()
    );
    // Council G9: a line sent straight to the client is captured as the client reads it, after its codepage.
    world
        .ok(
            "packets.inject",
            json!({ "player": "aliceHero", "direction": "out", "line": "msg 0 snow \u{2603}" }),
        )
        .await;
    let received = alice.wait_for("msg", CLOSE_WAIT).await.unwrap();
    let read = world
        .ok("packets.capture", json!({ "player": "aliceHero", "after": last }))
        .await;
    assert_eq!(read["lines"][0]["line"].as_str(), Some(received.as_str()));
    let last = read["last"].as_u64().unwrap();
    // Council G3: a command line's arguments are never captured (a fixture's carry a password): its name only.
    world
        .ok(
            "packets.inject",
            json!({ "player": "aliceHero", "direction": "in", "line": "$nosuch hunter2^and more" }),
        )
        .await;
    alice.wait_for("say", CLOSE_WAIT).await.unwrap();
    let read = world
        .ok("packets.capture", json!({ "player": "aliceHero", "after": last }))
        .await;
    assert_eq!(read["lines"][0]["line"], json!("$nosuch"), "{read}");
    assert!(!read.to_string().contains("hunter2"), "{read}");
    let last = read["last"].as_u64().unwrap();
    // Council J4: a line is read once, by the header the handlers and the wire log read (separators before it
    // skipped): a command after a separator is routed as a command and captured by its name only; any line the wire
    // log hides (`Char_DEL` carries a password) is captured by its header only.
    alice.send("Char_DEL 0 hunter3").await.unwrap();
    alice
        .send(r#" $fixture.apply {"account":"a","password":"hunter4"}"#)
        .await
        .unwrap();
    alice.send("^$nosuch hunter5").await.unwrap();
    // The front end runs lines at once: their answers may come in either order.
    let mut answers = Vec::new();
    for _ in 0..2 {
        answers.push(answer_of(&alice.wait_for("say", CLOSE_WAIT).await.unwrap()));
    }
    answers.sort();
    assert_eq!(
        answers,
        [
            (RED, "Unknown command $fixture.apply. $help lists yours.".to_owned()),
            (RED, "Unknown command $nosuch. $help lists yours.".to_owned())
        ]
    );
    let read = world
        .ok("packets.capture", json!({ "player": "aliceHero", "after": last }))
        .await;
    let sent: Vec<&str> = read["lines"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|line| line["direction"] == "in")
        .map(|line| line["line"].as_str().unwrap())
        .collect();
    assert_eq!(sent, ["Char_DEL", "$fixture.apply", "$nosuch"], "{read}");
    assert!(!read.to_string().contains("hunter"), "{read}");
    let last = read["last"].as_u64().unwrap();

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
                .ok("player.teleport", json!({ "player": "aliceHero", "x": 3, "y": 1 }))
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

/// Council J1: output the connection's queue refused (it overflowed) is not captured and answers no `wait.packet`:
/// the client never got it.
async fn a_capture_keeps_only_what_reached_the_connection_case(repos: Repositories) {
    const LIMIT: usize = 16 * 1024;
    let world = World::start_with(repos, |config| config.limits.connection.output_limit = LIMIT).await;
    let mut alice = world.enter("alice", Role::Player).await;
    // A line that fits is delivered and captured.
    world
        .ok("packets.capture", json!({ "player": "aliceHero", "action": "start" }))
        .await;
    world
        .ok("test.flood", json!({ "player": "aliceHero", "bytes": 10 }))
        .await;
    assert!(alice.wait_for("flood", CLOSE_WAIT).await.is_ok());
    let read = world.ok("packets.capture", json!({ "player": "aliceHero" })).await;
    let last = read["last"].as_u64().unwrap();
    assert!(
        read["lines"][last as usize - 1]["line"]
            .as_str()
            .unwrap()
            .starts_with("flood "),
        "{read}"
    );
    // One more than the queue takes: refused, and the connection ends.
    let (waited, _) = both(
        world.call(
            "wait.packet",
            json!({ "player": "aliceHero", "header": "flood", "timeout_ms": 30_000, "after": last }),
        ),
        async {
            tokio::time::sleep(Duration::from_millis(50)).await;
            world
                .ok("test.flood", json!({ "player": "aliceHero", "bytes": 2 * LIMIT }))
                .await
        },
    )
    .await;
    assert!(
        matches!(waited, Err(CallError::Command(CommandError::Refused(_)))),
        "{waited:?}"
    );
    world.stop().await;
}

/// Council J8: a runtime dropped without its stop, on a tokio runtime that stays up, still lets the `$` lines' queue
/// go: the front end's task ends although the commands (here also the test's) hold the hub that held the sender.
async fn the_front_end_ends_when_the_runtime_is_dropped_case(repos: Repositories) {
    let World { server, control, lines } = World::start(repos).await;
    let WorldServer { server, runtime } = server;
    drop(runtime);
    tokio::time::timeout(CLOSE_WAIT, lines)
        .await
        .expect("the front end's task ends with the runtime")
        .unwrap();
    drop(control);
    server.stop().await;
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
    assert!(steps["count"].as_u64().unwrap() >= 1, "{steps}");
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
    assert_eq!(memory["content"]["maps"], json!(6), "{memory}");
    assert!(memory["content"]["grid_bytes"].as_u64().unwrap() > 0);
    let shard = &memory["shards"][0];
    assert_eq!(shard["players"], json!(1));
    let player = shard["largest_player_bytes"].as_u64().unwrap();
    // A sanity bound on a player with its starting items and their events on the heap: the entity's own gate is
    // `player_entity_bytes` (`budgets.md` §1, 640; task 7.2's interaction box and gold log took this one past 1 KB).
    assert!(player > 0 && player <= 2048, "{shard}");
    assert!(shard["world_heap_bytes"].as_u64().unwrap() > 0);
    // This test binary installs the counting allocator (`tests/main.rs`).
    assert_eq!(memory["allocator"]["installed"], json!(true));
    assert!(memory["allocator"]["live_bytes"].as_i64().unwrap() > 0);
    assert_eq!(memory["shards"][1]["players"], json!(0));
    world.stop().await;
}

/// Council L5, `saves.md` §2: a clock change whose due work never ends (a timer that schedules itself at no delay) is
/// answered, as not settled, once the shard gave up on it after its batches; every further change is answered too
/// (none waits for ever, so their completions do not pile up). Once the work ends, an advance settles again.
async fn an_advance_that_never_settles_is_answered_case(repos: Repositories) {
    let world = World::start(repos).await;
    let _alice = world.enter("alice", Role::Player).await;
    SPINNING.store(true, Ordering::Relaxed);
    world.ok("test.spin", json!({ "player": "aliceHero" })).await;
    for _ in 0..2 {
        let advanced = tokio::time::timeout(Duration::from_secs(60), world.call("time.advance", json!({ "ms": 10 })))
            .await
            .expect("the advance is answered");
        assert!(
            matches!(&advanced, Err(CallError::Command(CommandError::Refused(m))) if m.contains("did not settle")),
            "{advanced:?}"
        );
    }
    SPINNING.store(false, Ordering::Relaxed);
    let advanced = tokio::time::timeout(Duration::from_secs(60), world.call("time.advance", json!({ "ms": 10 })))
        .await
        .expect("the advance is answered");
    assert!(advanced.is_ok(), "{advanced:?}");
    world.stop().await;
}

/// Council L7: the chat answers a step stages (a `$` line's refusal) reach the connection before the step's command
/// answers are released: an injected `$` line refused at once (its session's places are taken) is answered after its
/// refusal is in the connection's queue, so a `wait.packet` for it has its answer by then.
async fn an_injected_lines_answer_follows_its_refusal_case(repos: Repositories) {
    const TOO_MANY: &str = "too many commands at once; wait for their answers";
    let world = World::start(repos).await;
    let mut admin = world.enter("admin", Role::Administrator).await;
    // Both of the session's places are taken.
    admin
        .send_all(&["$wait.packet adminHero nothing 5000"; 2])
        .await
        .unwrap();
    tokio::time::sleep(Duration::from_millis(200)).await;
    let mut said = Box::pin(world.call("wait.packet", json!({ "player": "adminHero", "header": "say" })));
    // Registered: the wait answers nothing yet.
    assert!(
        tokio::time::timeout(Duration::from_millis(200), &mut said)
            .await
            .is_err()
    );
    // The injection's answer is watched by polling without a pause (a waker that does nothing), so it is seen within
    // a poll of its release; at that moment the refusal must already be in the connection's queue and captured,
    // which answered the wait. Releasing the answer first would leave the wait unanswered for the microseconds the
    // refusal takes to encode and queue.
    let mut inject = Box::pin(world.call(
        "packets.inject",
        json!({ "player": "adminHero", "direction": "in", "line": "$nosuch" }),
    ));
    let (injected, refusal) = {
        let mut cx = std::task::Context::from_waker(std::task::Waker::noop());
        let deadline = std::time::Instant::now() + CLOSE_WAIT;
        let injected = loop {
            if let std::task::Poll::Ready(injected) = inject.as_mut().poll(&mut cx) {
                break injected.unwrap();
            }
            assert!(std::time::Instant::now() < deadline, "the injection is answered");
            std::hint::spin_loop();
        };
        let std::task::Poll::Ready(refusal) = said.as_mut().poll(&mut cx) else {
            panic!("the injection was answered before its refusal reached the connection");
        };
        (injected, refusal.unwrap())
    };
    assert_eq!(injected["sent"], json!(true));
    // The refusal is the injected line's answer (council L4).
    assert_eq!(injected["answered"], json!(true));
    assert!(refusal["line"].as_str().unwrap().ends_with(TOO_MANY), "{refusal}");
    let (color, text) = answer_of(&admin.wait_for("say", CLOSE_WAIT).await.unwrap());
    assert_eq!((color, text.as_str()), (RED, TOO_MANY));
    drop((said, inject));
    world.stop().await;
}

/// Moves the clock on until `player`'s periodic save is written and nothing changed since: a channel move then has no
/// save to wait for and goes in the step of its command.
async fn saved(world: &World, player: &str) {
    world.ok("time.advance", json!({ "ms": 300_000 })).await;
    let deadline = tokio::time::Instant::now() + CLOSE_WAIT;
    loop {
        let save = world.ok("player.inspect", json!({ "player": player })).await["save"].clone();
        if save["dirty"] == json!(false) && save["answered"] == save["sent"] {
            return;
        }
        assert!(tokio::time::Instant::now() < deadline, "{save}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Council B R6: a channel move's `mz` and `it` go through the host's captured path (a capture and `wait.packet` see
/// them, `commands.md` §8), and the command's answer is released only after them (`commands.md` §3): the wait for
/// `it` has its answer by the time `channel.move` answers.
async fn a_channel_move_is_captured_and_answered_after_its_packets_case(repos: Repositories) {
    let world = World::start(repos).await;
    let mut alice = world.enter("alice", Role::Player).await;
    saved(&world, "aliceHero").await;
    let mut wait = Box::pin(world.call("wait.packet", json!({ "player": "aliceHero", "header": "it" })));
    assert!(
        tokio::time::timeout(Duration::from_millis(200), wait.as_mut())
            .await
            .is_err(),
        "the wait is registered and waits"
    );
    world
        .ok("channel.move", json!({ "channel": 2, "player": "aliceHero" }))
        .await;
    let Poll::Ready(waited) = wait.as_mut().poll(&mut Context::from_waker(Waker::noop())) else {
        panic!("the move's `it` was not captured before the command's answer");
    };
    assert_eq!(waited.unwrap()["line"], json!("it 3"));
    drop(wait);
    assert!(
        alice
            .wait_for("mz", CLOSE_WAIT)
            .await
            .unwrap()
            .starts_with("mz 127.0.0.1 ")
    );
    assert_eq!(alice.recv().await.unwrap(), "it 3");
    assert!(alice.closed_within(CLOSE_WAIT).await);
    world.stop().await;
}

/// Council B R6: a game master's own `$channel.move 2`, with no save to wait for: the move waits for the line's chat
/// answer, so the game master reads it, then `mz` and `it`, then the connection ends (`channels.md` §1 step 6).
async fn a_game_masters_own_move_is_answered_in_the_chat_before_mz_case(repos: Repositories) {
    let world = World::start(repos).await;
    let mut gm = world.enter("gm", Role::GameMaster).await;
    saved(&world, "gmHero").await;
    gm.send("$channel.move 2").await.unwrap();
    let mut lines = Vec::new();
    loop {
        match gm.recv_within(CLOSE_WAIT).await {
            Ok(line) => lines.push(line),
            Err(client::ClientError::Closed) => break,
            Err(error) => panic!("{error}: {lines:?}"),
        }
    }
    // After the rest of its map join.
    let answer = lines
        .iter()
        .position(|line| line.starts_with("say "))
        .expect("a chat answer");
    let headers: Vec<&str> = lines[answer..].iter().map(|line| game_api::header_of(line)).collect();
    assert_eq!(headers, ["say", "mz", "it"], "{lines:?}");
    let (color, text) = answer_of(&lines[answer]);
    assert_eq!(color, GREEN);
    assert_eq!(text, "Moving gmHero to channel 2.");
    world.stop().await;
}

/// How soon a channel move that waits for nothing slow is done: far below the minute of the waits that must not hold
/// it (council B S1).
const PROMPT: Duration = Duration::from_secs(10);

/// What a game master reads until its connection ends (within [`PROMPT`]), from its own move's answer on: the move's
/// chat answer (green), then `mz` and `it` (`channels.md` §1 step 6).
async fn own_move_ends(client: &mut ChannelClient, channel: u8) {
    let deadline = tokio::time::Instant::now() + PROMPT;
    let mut lines = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        match client.recv_within(left).await {
            Ok(line) => lines.push(line),
            Err(client::ClientError::Closed) => break,
            Err(error) => panic!("{error}: {lines:?}"),
        }
    }
    let answer = lines
        .iter()
        .rposition(|line| line.starts_with("say "))
        .expect("a chat answer");
    let headers: Vec<&str> = lines[answer..].iter().map(|line| game_api::header_of(line)).collect();
    assert_eq!(headers, ["say", "mz", "it"], "{lines:?}");
    let (color, text) = answer_of(&lines[answer]);
    assert_eq!(color, GREEN, "{text}");
    assert!(text.ends_with(&format!(" to channel {channel}.")), "{text}");
}

/// Waits until each of `players` is captured: its `$wait.packet` runs on the front end, in one of its slots.
async fn captured(world: &World, players: &[String]) {
    let deadline = tokio::time::Instant::now() + CLOSE_WAIT;
    loop {
        let sessions = world.ok("sessions.list", no_args()).await;
        let all = players.iter().all(|name| {
            sessions
                .as_array()
                .unwrap()
                .iter()
                .any(|session| session["name"] == json!(name) && session["captured"] == json!(true))
        });
        if all {
            return;
        }
        assert!(tokio::time::Instant::now() < deadline, "{sessions}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
}

/// Council B S1 (a): game masters on two shards move each to the other's channel at once. Each move's line needs the
/// other shard's `NotFound`; a shard that held its answers while its own move waited made both wait for good. A wait
/// of each, running first, makes the two moves overlap (a move once waited for all of its player's lines).
async fn two_game_masters_on_two_shards_move_at_once_case(repos: Repositories) {
    let world = World::start(repos).await;
    let mut one = world.enter_on("one", Role::Administrator, 1).await;
    let mut two = world.enter_on("two", Role::Administrator, 2).await;
    saved(&world, "oneHero").await;
    saved(&world, "twoHero").await;
    one.send("$wait.packet oneHero flood 60000").await.unwrap();
    two.send("$wait.packet twoHero flood 60000").await.unwrap();
    captured(&world, &["oneHero".into(), "twoHero".into()]).await;
    one.send("$channel.move 2").await.unwrap();
    two.send("$channel.move 1").await.unwrap();
    own_move_ends(&mut one, 2).await;
    own_move_ends(&mut two, 1).await;
    // The shards answer the operator.
    world.ok("players.list", no_args()).await;
    world.stop().await;
}

/// Council B S1 (b): the mover's second line waits for a front-end slot (`control::game::GAME_CALLS`, all taken by
/// waits) behind another session's wait. The move goes after the answer of its own line, not of that one: a move that
/// waited for every line of its player waited here for a minute (and, had the running lines needed answers its shard
/// held meanwhile, for ever).
async fn a_movers_line_waiting_for_a_front_end_slot_does_not_hold_the_move_case(repos: Repositories) {
    /// Long enough for the shard to hand a line it read to the front end, so the lines queue in the order sent.
    const HANDED: Duration = Duration::from_millis(100);
    let world = World::start(repos).await;
    let mut waiting = Vec::new();
    let mut names = Vec::new();
    for n in 1..=control::game::GAME_CALLS + 1 {
        let name = format!("w{n}");
        waiting.push(world.enter(&name, Role::Administrator).await);
        names.push(format!("{name}Hero"));
    }
    let mut mover = world.enter("mover", Role::Administrator).await;
    saved(&world, "moverHero").await;
    // Every slot taken.
    for (client, name) in waiting.iter_mut().zip(&names).take(control::game::GAME_CALLS) {
        client.send(&format!("$wait.packet {name} flood 60000")).await.unwrap();
    }
    captured(&world, &names[..control::game::GAME_CALLS]).await;
    // In the front end's queue: the move, another wait, the mover's second line.
    mover.send("$channel.move 2").await.unwrap();
    tokio::time::sleep(HANDED).await;
    let late = &names[control::game::GAME_CALLS];
    waiting[control::game::GAME_CALLS]
        .send(&format!("$wait.packet {late} flood 60000"))
        .await
        .unwrap();
    tokio::time::sleep(HANDED).await;
    mover.send("$players").await.unwrap();
    // One wait ends: the move's line takes its slot, then the other wait; the mover's second line waits on.
    world.ok("test.flood", json!({ "player": names[0], "bytes": 8 })).await;
    own_move_ends(&mut mover, 2).await;
    // The waits end; the mover's second line then runs, and its answer has no connection to go to.
    for name in &names[1..] {
        world.ok("test.flood", json!({ "player": name, "bytes": 8 })).await;
    }
    for client in &mut waiting {
        let (color, _) = answer_of(&client.wait_for("say", CLOSE_WAIT).await.unwrap());
        assert_eq!(color, GREEN);
    }
    world.stop().await;
}

/// Council B S1 (c): the mover's own slow `$wait.packet` neither holds its move nor another command's answer on its
/// shard.
async fn a_movers_slow_wait_holds_neither_the_move_nor_other_answers_case(repos: Repositories) {
    let world = World::start(repos).await;
    let mut mover = world.enter("mover", Role::Administrator).await;
    let _bob = world.enter("bob", Role::Player).await;
    saved(&world, "moverHero").await;
    mover.send("$wait.packet moverHero flood 60000").await.unwrap();
    captured(&world, &["moverHero".into()]).await;
    mover.send("$channel.move 2").await.unwrap();
    let inspect = tokio::time::timeout(PROMPT, world.ok("player.inspect", json!({ "player": "bobHero" })))
        .await
        .expect("another command's answer is not held");
    assert!(inspect["character"].is_u64(), "{inspect}");
    own_move_ends(&mut mover, 2).await;
    world.stop().await;
}

/// The lines a client reads until `last` (included), within [`CLOSE_WAIT`].
async fn lines_until(client: &mut ChannelClient, last: impl Fn(&str) -> bool) -> Vec<String> {
    let mut lines = Vec::new();
    loop {
        let line = client
            .recv_within(CLOSE_WAIT)
            .await
            .unwrap_or_else(|e| panic!("{e}: {lines:?}"));
        let done = last(&line);
        lines.push(line);
        if done {
            return lines;
        }
    }
}

/// Council B S2: `packets.mark_joins` names a character before it enters; from its entry on, the host writes
/// `runtime::JOIN_END` right after the output of each step that joined it to a map, so two joins queued before the
/// client reads either stay apart (the simulator's place for it). Nobody else gets the line, a capture never sees it,
/// and `off` stops it at once.
async fn the_ends_of_a_marked_characters_map_joins_are_marked_case(repos: Repositories) {
    let marker = |line: &str| line == runtime::JOIN_END;
    let world = World::start(repos).await;
    let marked = world.ok("packets.mark_joins", json!({ "player": "ALICEHERO" })).await;
    assert_eq!(marked, json!({ "player": "ALICEHERO", "marked": true }));
    let mut alice = world.enter_to_map("alice", Role::Player, 1).await;
    let entry = lines_until(&mut alice, marker).await;
    // The rest of the entry's join (`enter` read up to `c_map`: the town's portals, then its NPC and its shop's
    // sign), then its end.
    assert!(entry[entry.len() - 2].starts_with("shop 2 "), "{entry:?}");
    assert!(entry[entry.len() - 3].starts_with("in 2 "), "{entry:?}");
    assert!(entry[entry.len() - 4].starts_with("gp "), "{entry:?}");
    // The friend lists come after the join, from the realm.
    alice.wait_for("blinit", CLOSE_WAIT).await.unwrap();
    let mut bob = world.enter("bob", Role::Player).await;
    alice.wait_for("in", CLOSE_WAIT).await.unwrap();
    world
        .ok("packets.capture", json!({ "player": "aliceHero", "action": "start" }))
        .await;

    for (map, x, y) in [(3, 10, 2), (1, 20, 11)] {
        world
            .ok(
                "player.teleport",
                json!({ "player": "aliceHero", "map": map, "x": x, "y": y }),
            )
            .await;
    }
    let first = lines_until(&mut alice, marker).await;
    let second = lines_until(&mut alice, marker).await;
    let headers =
        |lines: &[String]| -> Vec<String> { lines.iter().map(|line| game_api::header_of(line).to_owned()).collect() };
    for (join, map) in [(&first, 3), (&second, 1)] {
        let headers = headers(join);
        assert_eq!(headers[..3], ["c_map", "mapout", "c_info"], "{join:?}");
        assert_eq!(
            headers.iter().filter(|header| *header == "c_info").count(),
            1,
            "{join:?}"
        );
        let at = join.iter().find(|line| line.starts_with("at ")).unwrap();
        assert_eq!(at.split(' ').nth(2), Some(map.to_string().as_str()), "{join:?}");
    }
    // The town's join ends with Bo on it, then the town's NPC and its shop's sign.
    assert!(second[second.len() - 4].starts_with("in 1 bobHero "), "{second:?}");
    assert!(second[second.len() - 3].starts_with("in 2 "), "{second:?}");
    assert!(second[second.len() - 2].starts_with("shop 2 "), "{second:?}");

    // Bo is not marked: he sees Alice go and come, and no end of a join.
    let seen = lines_until(&mut bob, |line| line.starts_with("in 1 aliceHero ")).await;
    assert!(!seen.iter().any(|line| marker(line)), "{seen:?}");
    // A capture never holds the line.
    let read = world.ok("packets.capture", json!({ "player": "aliceHero" })).await;
    assert!(!read.to_string().contains(runtime::JOIN_END), "{read}");

    // No longer marked: the next join is followed by nothing of the kind.
    world
        .ok("packets.mark_joins", json!({ "player": "aliceHero", "state": "off" }))
        .await;
    world
        .ok(
            "player.teleport",
            json!({ "player": "aliceHero", "map": 3, "x": 10, "y": 2 }),
        )
        .await;
    world
        .ok("test.flood", json!({ "player": "aliceHero", "bytes": 8 }))
        .await;
    let after = lines_until(&mut alice, |line| line.starts_with("flood ")).await;
    assert!(after.iter().any(|line| line.starts_with("c_info ")), "{after:?}");
    assert!(!after.iter().any(|line| marker(line)), "{after:?}");
    world.stop().await;
}
