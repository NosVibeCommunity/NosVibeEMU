//! `gp` on the map join and `preq` in the simulator (`docs/spec/world/portals.md` §1–3): the reach and the cooldown at
//! their boundaries, what the leaver, the map it leaves and the map it joins receive, the save, random destinations,
//! portals on the same map, the types nobody takes, disabled portals, the dead.

use crate::support::{
    COOLDOWN, FIELD, SAFE_ROOM, TOWN, built, character, content, game, game_on, headers, login_as, place, player,
    position, preq, refused, saves, with_probe,
};
use content::CellPos;
use game_api::Role;
use ids::CharacterId;
use testkit::sim::{SessionId, Simulator, run_twice};

/// The town's portals, in ID order: (22, 6) to the field, (1, 6) to the corridor.
const TOWN_GP: [&str; 2] = ["gp 22 6 2 -1 1 0", "gp 1 6 3 -1 2 0"];
/// The field's: (1, 10) back to town, (30, 18) to a random cell of the safe room.
const FIELD_GP: [&str; 2] = ["gp 1 10 1 -1 3 0", "gp 30 18 4 -1 4 0"];

fn lines_with(lines: &[String], header: &str) -> Vec<String> {
    lines
        .iter()
        .filter(|line| line.split(' ').next() == Some(header))
        .cloned()
        .collect()
}

#[test]
fn the_map_join_lists_the_portals_of_the_map_after_the_character_and_before_the_players() {
    let mut sim = game(1);
    place(&mut sim, 2, TOWN, (12, 6));
    sim.store_mut().insert(character(1, TOWN, CellPos::new(21, 6)));
    let session = sim.enter(login_as(1, Role::Player)).unwrap();
    let lines = sim.received(session).unwrap();
    assert_eq!(lines_with(&lines, "gp"), TOWN_GP);
    let at = |header: &str| lines.iter().position(|l| l.starts_with(header)).unwrap();
    assert!(at("sc ") < at("gp ") && at("gp 1 6") < at("in "), "{lines:?}");
}

#[test]
fn a_portal_takes_the_player_to_its_destination_and_both_maps_see_it() {
    let mut sim = game(1);
    let town_watcher = place(&mut sim, 2, TOWN, (12, 6));
    let field_watcher = place(&mut sim, 3, FIELD, (10, 10));
    let taker = place(&mut sim, 1, TOWN, (21, 6));
    sim.received(town_watcher).unwrap();
    sim.advance(COOLDOWN).unwrap();

    preq(&mut sim, taker);
    assert_eq!(position(&sim, taker), (FIELD, CellPos::new(3, 10)));
    let lines = sim.received(taker).unwrap();
    let order: Vec<_> = lines.iter().map(|l| l.split(' ').next().unwrap()).collect();
    assert_eq!(
        order,
        [
            "c_map", "mapout", "c_info", "c_mode", "equip", "lev", "stat", "at", "cond", "eq", "c_map", "sc", "pairy",
            "gp", "gp", "in", "in", "in", "in", "in", "shop"
        ],
        "the watcher's `in`, then the field's three monsters, its NPC and its shop sign (the monsters system)"
    );
    assert_eq!(lines[0], "c_map 0 1001 0", "leaving the town");
    assert_eq!(lines_with(&lines, "at"), ["at 1 2 3 10 2 0 2 -1"]);
    assert_eq!(lines_with(&lines, "gp"), FIELD_GP);
    assert!(lines[15].starts_with("in 1 Hero3 - 3 10 10 "), "{}", lines[15]);
    assert_eq!(sim.received(town_watcher).unwrap(), ["out 1 1"]);
    // The field's monsters walk meanwhile (`mv 3`, `eff`): only players' packets are read here.
    let arrival = lines_with(&sim.received(field_watcher).unwrap(), "in");
    assert_eq!(arrival.len(), 1);
    assert!(arrival[0].starts_with("in 1 Hero1 - 1 3 10 "), "{arrival:?}");

    // The map change saves the new place.
    assert_eq!(saves(&sim), [(CharacterId::new(1), 2)]);
    assert_eq!(
        sim.store().position(CharacterId::new(1)),
        Some((FIELD, CellPos::new(3, 10)))
    );
}

#[test]
fn a_portal_is_taken_from_its_cell_and_the_eight_around_it_only() {
    // Portal 1 stands on (22, 6); column 23 is the town's wall.
    let within = [(21, 5), (22, 5), (21, 6), (22, 6), (21, 7), (22, 7)];
    let beyond = [(20, 6), (20, 5), (22, 4), (22, 8), (20, 8)];
    for (cell, taken) in within
        .iter()
        .map(|c| (c, true))
        .chain(beyond.iter().map(|c| (c, false)))
    {
        let mut sim = game(1);
        let taker = place(&mut sim, 1, TOWN, *cell);
        sim.advance(COOLDOWN).unwrap();
        preq(&mut sim, taker);
        let map = position(&sim, taker).0;
        assert_eq!(map == FIELD, taken, "from {cell:?}");
        assert_eq!(refused(&sim), u64::from(!taken), "from {cell:?}");
        if !taken {
            assert!(sim.received(taker).unwrap().is_empty(), "a refusal has no answer");
        }
    }
}

#[test]
fn a_portal_is_refused_until_the_cooldown_after_the_last_map_change() {
    let mut sim = game(1);
    let taker = place(&mut sim, 1, TOWN, (21, 6));
    // Entering the world is a map change at time 0.
    sim.advance(COOLDOWN - 1).unwrap();
    sim.received(taker).unwrap();
    preq(&mut sim, taker);
    assert_eq!(position(&sim, taker).0, TOWN);
    assert_eq!(refused(&sim), 1);
    // Answered in the chat, to the taker only (reference server: portal request handler, `say`, colour 10).
    assert_eq!(
        sim.received(taker).unwrap(),
        ["say 1 1 10 You will be able to move shortly."]
    );
    sim.advance(1).unwrap();
    preq(&mut sim, taker);
    assert_eq!(position(&sim, taker), (FIELD, CellPos::new(3, 10)));

    // The field's portal back stands two cells away: one step west, then the cooldown counts from the arrival.
    sim.send(taker, &[&walk(2, 10)]).unwrap();
    assert_eq!(position(&sim, taker), (FIELD, CellPos::new(2, 10)));
    sim.advance(COOLDOWN - 1).unwrap();
    preq(&mut sim, taker);
    assert_eq!(position(&sim, taker).0, FIELD);
    assert_eq!(refused(&sim), 2);
    sim.advance(1).unwrap();
    preq(&mut sim, taker);
    assert_eq!(position(&sim, taker), (TOWN, CellPos::new(20, 6)));
}

fn walk(x: u16, y: u16) -> String {
    format!("walk {x} {y} {} 14", packets::movement::Walk::check_of(x, y))
}

/// Dead through combat's damage path (`player.kill`) once the cooldown is over.
#[test]
fn a_dead_player_takes_no_portal() {
    let mut sim = game(1);
    sim.store_mut().insert(character(1, TOWN, CellPos::new(21, 6)));
    let taker = sim.enter(login_as(1, Role::Player)).unwrap();
    sim.advance(COOLDOWN).unwrap();
    sim.command(
        crate::support::CH1,
        "player.kill",
        "player=Hero1",
        testkit::sim::CommandCaller::Operator,
    )
    .unwrap()
    .unwrap();
    preq(&mut sim, taker);
    assert_eq!(position(&sim, taker).0, TOWN);
    assert_eq!(refused(&sim), 1);
}

#[test]
fn a_random_destination_is_an_open_cell_of_its_map_and_the_same_for_the_same_seed() {
    let scenario = |sim: &mut Simulator| {
        let taker = place(sim, 1, FIELD, (29, 17));
        sim.advance(COOLDOWN)?;
        sim.send(taker, &["preq"])
    };
    let make = || game(7);
    run_twice(make, scenario).unwrap();

    let mut sim = make();
    scenario(&mut sim).unwrap();
    let (map, cell) = position(&sim, SessionId::new(1));
    assert_eq!(map, SAFE_ROOM);
    let content = content();
    let grid = content.view::<crate::support::GridReads>().grid(SAFE_ROOM).unwrap();
    for dx in -1..=1_i32 {
        for dy in -1..=1_i32 {
            let near = CellPos::new(
                u16::try_from(i32::from(cell.x) + dx).unwrap(),
                u16::try_from(i32::from(cell.y) + dy).unwrap(),
            );
            assert!(grid.is_walkable(near), "{cell:?} has room around it");
        }
    }
}

#[test]
fn a_portal_to_its_own_map_moves_the_player_at_once_for_the_whole_map() {
    let mut sim = game_on(built(), 1);
    let watcher = place(&mut sim, 2, TOWN, (11, 7));
    let taker = place(&mut sim, 1, TOWN, (3, 3));
    sim.received(watcher).unwrap();
    sim.advance(COOLDOWN).unwrap();
    preq(&mut sim, taker);
    assert_eq!(position(&sim, taker), (TOWN, CellPos::new(9, 5)));
    assert_eq!(sim.received(taker).unwrap(), ["tp 1 1 9 5 0"]);
    assert_eq!(sim.received(watcher).unwrap(), ["tp 1 1 9 5 0"]);
    assert!(saves(&sim).is_empty(), "saved later, as a walk is");
    assert!(player(&sim, taker).save().dirty);
    // Not a map change: the cooldown does not start again.
    assert_eq!(player(&sim, taker).map_changed_at().as_millis(), 0);
}

#[test]
fn an_invisible_game_master_is_moved_on_its_map_for_itself_only() {
    let mut sim = with_probe(built());
    let watcher = place(&mut sim, 2, TOWN, (11, 7));
    let taker = place(&mut sim, 1, TOWN, (3, 3));
    sim.send(taker, &["hide"]).unwrap();
    sim.advance(COOLDOWN).unwrap();
    preq(&mut sim, taker);
    assert_eq!(sim.received(taker).unwrap(), ["tp 1 1 9 5 0"]);
    assert!(sim.received(watcher).unwrap().is_empty());
}

#[test]
fn portals_of_a_type_nobody_takes_or_disabled_are_refused_and_the_first_within_reach_counts() {
    // (5, 3) reaches the raid portal (5, 2) only; (6, 3) reaches it and portal 3 (6, 2) behind it; (2, 5) reaches the
    // disabled portal (2, 6).
    for cell in [(5, 3), (6, 3), (2, 5)] {
        let mut sim = game_on(built(), 1);
        let taker = place(&mut sim, 1, TOWN, cell);
        sim.advance(COOLDOWN).unwrap();
        preq(&mut sim, taker);
        assert_eq!(position(&sim, taker).0, TOWN, "from {cell:?}");
        assert_eq!(refused(&sim), 1);
    }
    // (7, 3) reaches portal 3 alone; (9, 7) the shop teleport (20).
    for (cell, to) in [((7, 3), (2, 2)), ((9, 7), (4, 4))] {
        let mut sim = game_on(built(), 1);
        let taker = place(&mut sim, 1, TOWN, cell);
        sim.advance(COOLDOWN).unwrap();
        preq(&mut sim, taker);
        assert_eq!(
            position(&sim, taker),
            (FIELD, CellPos::new(to.0, to.1)),
            "from {cell:?}"
        );
    }
}

#[test]
fn a_disabled_portal_is_listed_as_disabled() {
    let mut sim = game_on(built(), 1);
    sim.store_mut().insert(character(1, TOWN, CellPos::new(1, 1)));
    let session = sim.enter(login_as(1, Role::Player)).unwrap();
    let lines = sim.received(session).unwrap();
    assert_eq!(
        lines_with(&lines, "gp"),
        [
            "gp 2 2 1 -1 1 0",
            "gp 5 2 2 8 2 0",
            "gp 6 2 2 -1 3 0",
            "gp 2 6 2 -1 4 1",
            "gp 9 6 2 20 5 0"
        ]
    );
}

#[test]
fn a_confirmed_preq_takes_the_portal_and_other_values_are_dropped() {
    let mut sim = game(1);
    let taker = place(&mut sim, 1, TOWN, (21, 6));
    sim.advance(COOLDOWN).unwrap();
    sim.send(taker, &["preq 2", "preq x"]).unwrap();
    assert_eq!(position(&sim, taker).0, TOWN);
    assert_eq!(refused(&sim), 2, "malformed: the booleans are 0 and 1");
    sim.send(taker, &["preq 1"]).unwrap();
    assert_eq!(position(&sim, taker).0, FIELD);
    assert_eq!(headers(&mut sim, taker).first().map(String::as_str), Some("c_map"));
}

/// `packets.md` §0, `portals.md` §2: the client answers the portal dialog with `#preq^1`; the dispatcher reads it as
/// `preq 1` (reference server: channel session drops the `#`, `^` separates the fields).
#[test]
fn the_dialog_answer_hash_preq_takes_the_portal() {
    let mut sim = game(1);
    let taker = place(&mut sim, 1, TOWN, (21, 6));
    sim.advance(COOLDOWN).unwrap();
    sim.send(taker, &["#preq^1"]).unwrap();
    assert_eq!(position(&sim, taker).0, FIELD);
    assert_eq!(refused(&sim), 0);
}

/// The cooldown is answered before anything else (reference server: portal request handler), with no portal near; a
/// dead player or one with no portal near after the cooldown gets no answer.
#[test]
fn only_the_cooldown_is_answered_even_with_no_portal_near() {
    let mut sim = game(1);
    let taker = place(&mut sim, 1, TOWN, (12, 6));
    let watcher = place(&mut sim, 2, TOWN, (13, 6));
    sim.received(taker).unwrap();
    preq(&mut sim, taker);
    assert_eq!(
        sim.received(taker).unwrap(),
        ["say 1 1 10 You will be able to move shortly."]
    );
    assert!(sim.received(watcher).unwrap().is_empty(), "to the taker only");
    sim.advance(COOLDOWN).unwrap();
    sim.received(taker).unwrap();
    preq(&mut sim, taker);
    assert!(sim.received(taker).unwrap().is_empty(), "no portal near: silent");
    assert_eq!(refused(&sim), 2);
}
