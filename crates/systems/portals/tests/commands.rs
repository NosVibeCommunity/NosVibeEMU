//! `player.teleport` and `channel.move` in the simulator (`docs/spec/world/portals.md` §4, `channels.md` §2): the
//! keyed arguments, every refusal, the caller in game, and what the move asks of the host.

use crate::support::{CH1, CORRIDOR, FIELD, TOWN, content, game, place, place_as, position, saves};
use content::CellPos;
use game_api::{CommandError, Role};
use ids::{ChannelId, CharacterId};
use testkit::sim::{CommandCaller, HostEvent, SessionId, Simulator};

fn run(sim: &mut Simulator, name: &str, args: &str, caller: CommandCaller) -> Result<String, CommandError> {
    sim.command(CH1, name, args, caller).unwrap()
}

fn operator(sim: &mut Simulator, name: &str, args: &str) -> Result<String, CommandError> {
    run(sim, name, args, CommandCaller::Operator)
}

#[test]
fn a_teleport_to_another_map_changes_the_map_and_saves() {
    let mut sim = game(1);
    let watcher = place(&mut sim, 2, TOWN, (12, 6));
    let moved = place(&mut sim, 1, TOWN, (5, 6));
    sim.received(watcher).unwrap();
    let answer = operator(&mut sim, "player.teleport", "player=hero1 map=3 x=10 y=2");
    assert_eq!(
        answer.as_deref(),
        Ok(r#"{"player":"Hero1","character":1,"map":3,"x":10,"y":2}"#)
    );
    assert_eq!(position(&sim, moved), (CORRIDOR, CellPos::new(10, 2)));
    let lines = sim.received(moved).unwrap();
    assert_eq!(&lines[..2], ["c_map 0 1001 0", "mapout"]);
    assert!(lines.contains(&"at 1 3 10 2 2 0 3 -1".to_owned()), "{lines:?}");
    assert_eq!(sim.received(watcher).unwrap(), ["out 1 1"]);
    assert_eq!(saves(&sim), [(CharacterId::new(1), 2)]);
}

#[test]
fn a_teleport_on_the_players_own_map_is_a_tp_for_the_map() {
    let mut sim = game(1);
    let watcher = place(&mut sim, 2, TOWN, (12, 6));
    let moved = place(&mut sim, 1, TOWN, (5, 6));
    sim.received(watcher).unwrap();
    operator(&mut sim, "player.teleport", "map=1 x=20 y=11 player=Hero1").unwrap();
    assert_eq!(position(&sim, moved), (TOWN, CellPos::new(20, 11)));
    assert_eq!(sim.received(moved).unwrap(), ["tp 1 1 20 11 0"]);
    assert_eq!(sim.received(watcher).unwrap(), ["tp 1 1 20 11 0"]);
}

#[test]
fn a_teleport_without_a_cell_picks_an_open_cell_of_the_map() {
    let mut sim = game(3);
    let moved = place(&mut sim, 1, TOWN, (5, 6));
    let answer = operator(&mut sim, "player.teleport", "player=Hero1 map=2").unwrap();
    let (map, cell) = position(&sim, moved);
    assert_eq!(map, FIELD);
    assert!(content().map(FIELD).unwrap().grid().is_walkable(cell));
    assert!(
        answer.ends_with(&format!(r#""map":2,"x":{},"y":{}}}"#, cell.x, cell.y)),
        "{answer}"
    );
}

#[test]
fn a_teleport_refuses_what_does_not_exist_or_does_not_fit() {
    let mut sim = game(1);
    place(&mut sim, 1, TOWN, (5, 6));
    let usage = CommandError::Usage("player=<name> map=<id> [x=<x> y=<y>]");
    for (args, error) in [
        ("player=Nobody map=1", CommandError::NotFound("player")),
        ("player=Hero1 map=99", CommandError::NotFound("map")),
        (
            "player=Hero1 map=1 x=0 y=0",
            CommandError::Refused("the cell is not walkable"),
        ),
        (
            "player=Hero1 map=1 x=500 y=3",
            CommandError::Refused("the cell is not walkable"),
        ),
        ("player=Hero1 map=1 x=3", usage),
        ("player=Hero1", usage),
        ("player=Hero1 map=one", usage),
        ("player=Hero1 map=1 x=-1 y=3", usage),
        ("map=1 x=3 y=3", usage),
    ] {
        assert_eq!(operator(&mut sim, "player.teleport", args), Err(error), "{args}");
    }
    assert_eq!(position(&sim, SessionId::new(1)), (TOWN, CellPos::new(5, 6)));
}

#[test]
fn a_game_master_in_game_teleports_itself_and_a_player_may_not() {
    let mut sim = game(1);
    let master = place_as(&mut sim, 1, TOWN, (5, 6), Role::GameMaster);
    let player = place(&mut sim, 2, TOWN, (12, 6));
    let caller = CommandCaller::Session(master);
    run(&mut sim, "player.teleport", "map=1 x=6 y=6", caller).unwrap();
    assert_eq!(position(&sim, master), (TOWN, CellPos::new(6, 6)));
    run(&mut sim, "player.teleport", "player=Hero2 map=1 x=7 y=6", caller).unwrap();
    assert_eq!(position(&sim, player), (TOWN, CellPos::new(7, 6)));
    assert_eq!(
        run(
            &mut sim,
            "player.teleport",
            "map=1 x=8 y=6",
            CommandCaller::Session(player)
        ),
        Err(CommandError::Forbidden)
    );
}

#[test]
fn a_channel_move_saves_then_asks_the_host_to_move_the_session() {
    let mut sim = game(1);
    let moving = place(&mut sim, 1, TOWN, (5, 6));
    sim.send(
        moving,
        &[&format!("walk 6 6 {} 14", packets::movement::Walk::check_of(6, 6))],
    )
    .unwrap();
    let answer = operator(&mut sim, "channel.move", "player=Hero1 channel=2");
    assert_eq!(answer.as_deref(), Ok(r#"{"player":"Hero1","character":1,"channel":2}"#));
    // The save of the walk first, then the move (the host waits for that save before it sends `mz`).
    let events: Vec<_> = sim
        .events()
        .iter()
        .filter(|e| matches!(e, HostEvent::Saved { .. } | HostEvent::ChannelMove { .. }))
        .cloned()
        .collect();
    assert_eq!(
        events,
        [
            HostEvent::ChannelMove {
                session: moving,
                channel: ChannelId::new(2)
            },
            HostEvent::Saved {
                character: CharacterId::new(1),
                version: 2,
                applied: true
            },
        ],
        "the simulator applies saves at the next round: the move records first, the save it waits for is version 2"
    );
}

#[test]
fn a_channel_move_refuses_the_players_own_channel_and_bad_arguments() {
    let mut sim = game(1);
    place(&mut sim, 1, TOWN, (5, 6));
    let usage = CommandError::Usage("player=<name> channel=<id>");
    for (args, error) in [
        (
            "player=Hero1 channel=1",
            CommandError::Refused("the player is on that channel already"),
        ),
        ("player=Nobody channel=2", CommandError::NotFound("player")),
        ("player=Hero1", usage),
        ("player=Hero1 channel=256", usage),
        ("channel=2", usage),
    ] {
        assert_eq!(operator(&mut sim, "channel.move", args), Err(error), "{args}");
    }
    assert!(!sim.events().iter().any(|e| matches!(e, HostEvent::ChannelMove { .. })));
}
