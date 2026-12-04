//! The walk check in the simulator (`docs/spec/world/movement.md` §2): accepted and refused walks and what everyone
//! receives, the tolerance boundaries of each speed class, the expected cell after a rest, saves, invisibility.

use crate::support::{
    ARCHER, CORRIDOR, MAGE, SWORDSMAN, WATCHER, enter, game, player, position, refused, saves, send, with_probe,
};
use content::CellPos;
use ids::CharacterId;
use packets::movement::Walk;
use testkit::sim::Simulator;

/// A `walk` line as the client writes it, with its check value.
fn walk(x: u16, y: u16, speed: u8) -> String {
    format!("walk {x} {y} {} {speed}", Walk::check_of(x, y))
}

fn cond(n: u64, speed: u8) -> String {
    format!("cond 1 {n} 0 0 {speed}")
}

fn tp(n: u64, x: u16, y: u16) -> String {
    format!("tp 1 {n} {x} {y} 0")
}

fn mv(n: u64, x: u16, y: u16, speed: u8) -> String {
    format!("mv 1 {n} {x} {y} {speed}")
}

#[test]
fn an_accepted_walk_moves_the_player_and_shows_it_to_the_others() {
    let mut sim = game(1);
    let [walker, watcher] = enter(&mut sim, &[SWORDSMAN, WATCHER])[..] else {
        unreachable!()
    };
    send(&mut sim, walker, &walk(11, 2, 14));
    assert_eq!(position(&sim, walker), (CORRIDOR, CellPos::new(11, 2)));
    assert_eq!(sim.received(walker).unwrap(), [cond(SWORDSMAN, 14)]);
    assert_eq!(sim.received(watcher).unwrap(), [mv(SWORDSMAN, 11, 2, 14)]);
}

#[test]
fn a_refused_walk_leaves_the_player_and_puts_the_client_back_for_everyone() {
    let mut sim = game(1);
    let [walker, watcher] = enter(&mut sim, &[SWORDSMAN, WATCHER])[..] else {
        unreachable!()
    };
    send(&mut sim, walker, &walk(12, 2, 14));
    assert_eq!(position(&sim, walker), (CORRIDOR, CellPos::new(1, 2)));
    // `cond` to the walker, then `tp` on its cell to the whole map, the walker included.
    assert_eq!(
        sim.received(walker).unwrap(),
        [cond(SWORDSMAN, 14), tp(SWORDSMAN, 1, 2)]
    );
    assert_eq!(sim.received(watcher).unwrap(), [tp(SWORDSMAN, 1, 2)]);
    assert_eq!(refused(&sim), 0, "a refusal is an answer, not a dropped packet");
}

/// Walks `n` (standing on the first cell of its row) `cells` along its row; whether the walk was accepted.
fn walks_along_its_row(n: u64, speed: u8, cells: u16) -> bool {
    let mut sim = game(1);
    let [walker] = enter(&mut sim, &[n])[..] else {
        unreachable!()
    };
    let (_, start) = position(&sim, walker);
    let target = CellPos::new(start.x + cells, start.y);
    send(&mut sim, walker, &walk(target.x, target.y, speed));
    let lines = sim.received(walker).unwrap();
    let accepted = position(&sim, walker) == (CORRIDOR, target);
    assert_eq!(lines.len(), if accepted { 1 } else { 2 }, "{lines:?}");
    accepted
}

#[test]
fn a_mage_at_speed_13_walks_10_cells_and_not_11() {
    // 13 × 0.4 + 5 = 10.2 cells.
    assert!(walks_along_its_row(MAGE, 13, 10));
    assert!(!walks_along_its_row(MAGE, 13, 11));
}

#[test]
fn a_swordsman_at_speed_14_walks_10_cells_and_not_11() {
    // 14 × 0.4 + 5 = 10.6 cells.
    assert!(walks_along_its_row(SWORDSMAN, 14, 10));
    assert!(!walks_along_its_row(SWORDSMAN, 14, 11));
}

#[test]
fn an_archer_at_speed_15_walks_exactly_11_cells_and_not_12() {
    // 15 × 0.4 + 5 = 11 cells, and a distance equal to the limit is accepted.
    assert!(walks_along_its_row(ARCHER, 15, 11));
    assert!(!walks_along_its_row(ARCHER, 15, 12));
}

#[test]
fn a_diagonal_walk_is_measured_in_a_straight_line() {
    // The mage on (1, 1): (11, 3) is √104 ≈ 10.198 away, inside 10.2.
    let mut sim = game(1);
    let [mage] = enter(&mut sim, &[MAGE])[..] else {
        unreachable!()
    };
    send(&mut sim, mage, &walk(11, 3, 13));
    assert_eq!(position(&sim, mage), (CORRIDOR, CellPos::new(11, 3)));
    // Back to the row's start: (1, 1) is as far.
    send(&mut sim, mage, &walk(1, 1, 13));
    assert_eq!(position(&sim, mage), (CORRIDOR, CellPos::new(1, 1)));
}

#[test]
fn a_walk_onto_a_blocked_cell_or_off_the_grid_is_refused() {
    let mut sim = game(1);
    let [walker] = enter(&mut sim, &[SWORDSMAN])[..] else {
        unreachable!()
    };
    send(&mut sim, walker, &walk(10, 2, 14));
    sim.received(walker).unwrap();
    // The pillar on (20, 2), the wall on row 0, beyond the corridor's last column.
    for (x, y) in [(20, 2), (10, 0), (10, 4), (40, 2)] {
        send(&mut sim, walker, &walk(x, y, 14));
        assert_eq!(
            sim.received(walker).unwrap(),
            [cond(SWORDSMAN, 14), tp(SWORDSMAN, 10, 2)]
        );
        assert_eq!(position(&sim, walker), (CORRIDOR, CellPos::new(10, 2)));
    }
}

#[test]
fn a_walk_onto_the_players_own_cell_is_accepted() {
    let mut sim = game(1);
    let [walker, watcher] = enter(&mut sim, &[SWORDSMAN, WATCHER])[..] else {
        unreachable!()
    };
    send(&mut sim, walker, &walk(1, 2, 14));
    assert_eq!(sim.received(walker).unwrap(), [cond(SWORDSMAN, 14)]);
    assert_eq!(sim.received(watcher).unwrap(), [mv(SWORDSMAN, 1, 2, 14)]);
}

#[test]
fn a_walk_at_another_speed_is_corrected_and_still_checked_at_the_players() {
    let mut sim = game(1);
    let [walker, watcher] = enter(&mut sim, &[SWORDSMAN, WATCHER])[..] else {
        unreachable!()
    };
    // The client claims 30: answered with the player's own speed, then checked at 14.
    send(&mut sim, walker, &walk(11, 2, 30));
    assert_eq!(
        sim.received(walker).unwrap(),
        [cond(SWORDSMAN, 14), cond(SWORDSMAN, 14)]
    );
    assert_eq!(sim.received(watcher).unwrap(), [mv(SWORDSMAN, 11, 2, 14)]);
    // 11 cells would be within 30 × 0.4 + 5, but not within the player's 10.6.
    send(&mut sim, walker, &walk(22, 2, 30));
    assert_eq!(
        sim.received(walker).unwrap(),
        [cond(SWORDSMAN, 14), cond(SWORDSMAN, 14), tp(SWORDSMAN, 11, 2)]
    );
    assert_eq!(position(&sim, walker), (CORRIDOR, CellPos::new(11, 2)));
}

#[test]
fn walks_in_a_row_are_measured_from_the_last_accepted_target() {
    // The client sends its next walk while it is still on its way: the server measures from where the last walk
    // goes, not from where the client is on its way, as the reference server does outside a rest.
    let mut sim = game(1);
    let [walker] = enter(&mut sim, &[SWORDSMAN])[..] else {
        unreachable!()
    };
    send(&mut sim, walker, &walk(11, 2, 14));
    sim.advance(100).unwrap();
    send(&mut sim, walker, &walk(21, 2, 14));
    sim.advance(100).unwrap();
    send(&mut sim, walker, &walk(31, 2, 14));
    assert_eq!(position(&sim, walker), (CORRIDOR, CellPos::new(31, 2)));
    let walk = player(&sim, walker).last_walk.expect("a walk was accepted");
    assert_eq!((walk.from, walk.to), (CellPos::new(21, 2), CellPos::new(31, 2)));
    // 10 cells at 14: 1785.7 ms, rounded down.
    assert_eq!(walk.until.millis_since(walk.at), 1785);
}

/// The swordsman walks 10 cells, sits down and stands up `rested_after` ms into that walk (1785 ms long), and walks
/// 10 more cells `walked_after` ms into it. Where it stands then.
fn walk_after_a_rest(rested_after: u64, walked_after: u64) -> CellPos {
    let mut sim = game(1);
    let [walker] = enter(&mut sim, &[SWORDSMAN])[..] else {
        unreachable!()
    };
    send(&mut sim, walker, &walk(11, 2, 14));
    sim.advance(rested_after).unwrap();
    send(&mut sim, walker, "rest 1 1 2");
    send(&mut sim, walker, "rest 1 1 2");
    sim.advance(walked_after - rested_after).unwrap();
    send(&mut sim, walker, &walk(21, 2, 14));
    position(&sim, walker).1
}

#[test]
fn within_a_second_of_a_rest_a_walk_is_measured_from_the_expected_cell() {
    // 400 ms into the walk the client is expected on (1 + 10 × 400 / 1785, 2) ≈ (3, 2): (21, 2) is 18 cells away.
    assert_eq!(walk_after_a_rest(300, 400), CellPos::new(11, 2));
    // Exactly a second after the rest, still: 1300 ms in, the client is expected on (8, 2), 13 cells away.
    assert_eq!(walk_after_a_rest(300, 1300), CellPos::new(11, 2));
    // A millisecond later the rest no longer counts: measured from (11, 2), 10 cells.
    assert_eq!(walk_after_a_rest(300, 1301), CellPos::new(21, 2));
    // Once the walk is over the client is expected on its target, rest or not.
    assert_eq!(walk_after_a_rest(1700, 1786), CellPos::new(21, 2));
}

#[test]
fn an_accepted_walk_is_saved_and_a_refused_one_is_not() {
    let mut sim = game(1);
    let [walker] = enter(&mut sim, &[SWORDSMAN])[..] else {
        unreachable!()
    };
    // A refused walk changes nothing: the periodic save (within the first 300 s) has nothing to save.
    send(&mut sim, walker, &walk(30, 2, 14));
    sim.advance(300_000).unwrap();
    assert!(saves(&sim).is_empty(), "{:?}", saves(&sim));
    // An accepted one marks the player: the next periodic save writes the new cell.
    send(&mut sim, walker, &walk(9, 3, 14));
    sim.advance(300_000).unwrap();
    assert_eq!(saves(&sim).len(), 1);
    let id = CharacterId::new(SWORDSMAN);
    assert_eq!(sim.store_mut().position(id), Some((CORRIDOR, CellPos::new(9, 3))));
    // And the exit saves the last one.
    send(&mut sim, walker, &walk(15, 1, 14));
    sim.disconnect(walker).unwrap();
    sim.step().unwrap();
    assert_eq!(sim.store_mut().position(id), Some((CORRIDOR, CellPos::new(15, 1))));
}

#[test]
fn an_invisible_walker_is_not_shown_and_its_refusals_reach_only_itself() {
    let mut sim = with_probe();
    let [walker, watcher] = enter(&mut sim, &[SWORDSMAN, WATCHER])[..] else {
        unreachable!()
    };
    send(&mut sim, walker, "hide");
    send(&mut sim, walker, &walk(11, 2, 14));
    assert_eq!(sim.received(walker).unwrap(), [cond(SWORDSMAN, 14)]);
    send(&mut sim, walker, &walk(30, 2, 14));
    assert_eq!(
        sim.received(walker).unwrap(),
        [cond(SWORDSMAN, 14), tp(SWORDSMAN, 11, 2)]
    );
    assert_eq!(sim.received(watcher).unwrap(), Vec::<String>::new());
    assert_eq!(position(&sim, walker), (CORRIDOR, CellPos::new(11, 2)));
}

#[test]
fn a_walk_that_does_not_read_is_dropped_without_an_answer() {
    let mut sim = game(1);
    let [walker, watcher] = enter(&mut sim, &[SWORDSMAN, WATCHER])[..] else {
        unreachable!()
    };
    for line in [
        "walk",
        "walk 5",
        "walk -1 2 0 14",
        "walk 5 2 0 300",
        "walk 70000 2 0 14",
    ] {
        send(&mut sim, walker, line);
    }
    assert_eq!(refused(&sim), 5);
    assert_eq!(sim.received(walker).unwrap(), Vec::<String>::new());
    assert_eq!(sim.received(watcher).unwrap(), Vec::<String>::new());
    assert_eq!(position(&sim, walker), (CORRIDOR, CellPos::new(1, 2)));
}

#[test]
fn a_wrong_check_value_is_ignored_as_the_reference_server_does() {
    let mut sim = game(1);
    let [walker] = enter(&mut sim, &[SWORDSMAN])[..] else {
        unreachable!()
    };
    // (5 + 2) mod 3 = 1: the client would send 1.
    send(&mut sim, walker, "walk 5 2 0 14");
    assert_eq!(position(&sim, walker), (CORRIDOR, CellPos::new(5, 2)));
}

/// Two clients walk, sit and turn: the same run twice gives the same transcript (plan §15.5).
#[test]
fn the_same_walks_give_the_same_transcript() {
    let scenario = |sim: &mut Simulator| {
        let walker = sim.enter(crate::support::login(SWORDSMAN))?;
        let watcher = sim.enter(crate::support::login(WATCHER))?;
        for (x, step) in [(11, 120), (21, 900), (35, 50), (25, 1000)] {
            sim.send(walker, &[&walk(x, 2, 14)])?;
            sim.advance(step)?;
        }
        sim.send(walker, &["rest 1 1 2", "dir 6 1 2"])?;
        sim.send(watcher, &[&walk(30, 1, 14), "rest 1 1 4"])?;
        sim.advance(300_000)?;
        sim.disconnect(walker)?;
        sim.step()
    };
    let transcript = testkit::sim::run_twice(|| game(7), scenario).unwrap();
    let text = transcript.render();
    assert!(text.contains("< mv 1 2 21 2 14"), "{text}");
    assert!(text.contains("< tp 1 2 21 2 0"), "{text}");
    assert!(text.contains("< rest 1 2 1"), "{text}");
}
