//! The walk check in the simulator (`docs/spec/world/movement.md` §2): accepted and refused walks and what everyone
//! receives, the tolerance boundaries of each speed class, the expected cell after a rest, saves, invisibility.

use crate::support::{
    ARCHER, CLIMBER, CORRIDOR, MAGE, SWORDSMAN, THICK_CLIMBER, THICK_WALL, WALL, WATCHER, enter, game, player,
    position, refused, saves, send, with_probe,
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

// The movement budget and the wall test (`docs/spec/world/movement.md` §2.7 and §2.8).

/// Sends walks of the swordsman back and forth along the corridor's row 2 (10 cells each, 1785 ms at 14), each one
/// `lead_ms` before the walk before it ends (0: as it arrives; 1785: as it starts it), `walks` of them. How many were
/// refused.
fn corridor_chain(lead_ms: u64, walks: usize) -> usize {
    let mut sim = game(1);
    let [walker] = enter(&mut sim, &[SWORDSMAN])[..] else {
        unreachable!()
    };
    let targets = [11, 21, 31, 21, 11, 1];
    let mut refusals = 0;
    for (k, x) in targets.iter().cycle().take(walks).enumerate() {
        if k > 0 {
            sim.advance(if k == 1 { 1785 - lead_ms } else { 1785 }).unwrap();
        }
        send(&mut sim, walker, &walk(*x, 2, 14));
        let lines = sim.received(walker).unwrap();
        if lines.len() > 1 {
            refusals += 1;
        }
    }
    refusals
}

#[test]
fn an_honest_client_walking_for_a_long_time_is_never_refused() {
    // Each walk sent as the last arrives, half way through it, or as it starts it: a hundred walks, 1000 cells.
    for lead in [0, 892, 1785] {
        assert_eq!(corridor_chain(lead, 100), 0, "sent {lead} ms ahead");
    }
}

#[test]
fn short_walks_faster_than_the_speed_are_refused_and_the_player_put_back() {
    // The speed hack: two-cell walks every 50 ms, back and forth between (3, 2) and (5, 2), each within the
    // tolerance of the last. At 14 one lasts 357 ms, charged 297: the walker owes 247 ms more at each, and the
    // allowance of 4784 ms runs out at the twentieth, counting the first to (3, 2).
    let mut sim = game(1);
    let [walker, watcher] = enter(&mut sim, &[SWORDSMAN, WATCHER])[..] else {
        unreachable!()
    };
    send(&mut sim, walker, &walk(3, 2, 14));
    sim.received(walker).unwrap();
    let mut x = 3;
    let mut refusals = Vec::new();
    for k in 0..40u64 {
        sim.advance(50).unwrap();
        let to = if x == 3 { 5 } else { 3 };
        send(&mut sim, walker, &walk(to, 2, 14));
        let lines = sim.received(walker).unwrap();
        if lines.len() == 1 {
            x = to;
        } else {
            assert_eq!(lines, [cond(SWORDSMAN, 14), tp(SWORDSMAN, x, 2)]);
            refusals.push(k);
        }
    }
    // Refused from the twentieth on, but for one walk in six or so as the 50 ms pay back what one owes.
    assert_eq!(refusals.first(), Some(&18), "{refusals:?}");
    assert!(refusals.len() > 15, "{refusals:?}");
    assert_eq!(position(&sim, walker), (CORRIDOR, CellPos::new(x, 2)));
    assert!(sim.received(watcher).unwrap().contains(&tp(SWORDSMAN, x, 2)));
    // Standing still pays the debt back: after 5 s the walks are accepted again.
    sim.advance(5000).unwrap();
    send(&mut sim, walker, &walk(x + 2, 2, 14));
    assert_eq!(sim.received(walker).unwrap(), [cond(SWORDSMAN, 14)]);
}

#[test]
fn sitting_down_and_standing_up_does_not_refill_the_budget() {
    // Two rests between walks would reset a budget that a rest restarted: they do not.
    let mut sim = game(1);
    let [walker] = enter(&mut sim, &[SWORDSMAN])[..] else {
        unreachable!()
    };
    let mut x = 1;
    let mut refused = false;
    for _ in 0..12 {
        sim.advance(20).unwrap();
        send(&mut sim, walker, "rest 1 1 2");
        send(&mut sim, walker, "rest 1 1 2");
        send(&mut sim, walker, &walk(x + 3, 2, 14));
        if sim.received(walker).unwrap().iter().any(|line| line.starts_with("tp ")) {
            refused = true;
            break;
        }
        x += 3;
    }
    assert!(refused, "reached {x}");
}

#[test]
fn a_change_of_map_starts_the_budget_again() {
    // A walker that spent its budget changes maps (the probe's `go`) and walks at once: accepted.
    let mut sim = with_probe();
    let [walker] = enter(&mut sim, &[SWORDSMAN])[..] else {
        unreachable!()
    };
    let mut x = 1;
    loop {
        send(&mut sim, walker, &walk(x + 3, 2, 14));
        if sim.received(walker).unwrap().len() > 1 {
            break;
        }
        x += 3;
    }
    send(&mut sim, walker, "go 3 5 2");
    sim.received(walker).unwrap();
    assert!(player(&sim, walker).last_walk.is_none());
    send(&mut sim, walker, &walk(8, 2, 14));
    assert_eq!(sim.received(walker).unwrap(), [cond(SWORDSMAN, 14)]);
}

#[test]
fn a_walk_across_a_wall_is_refused_and_one_around_its_corner_accepted() {
    let mut sim = crate::support::wall_game();
    let [climber] = enter(&mut sim, &[CLIMBER])[..] else {
        unreachable!()
    };
    // (10, 2) to (12, 2): two cells, but the way round the wall's foot is 8 down, two diagonals, 8 up: 18.8 cells,
    // beyond 1.5 × 10.6.
    send(&mut sim, climber, &walk(12, 2, 14));
    assert_eq!(sim.received(climber).unwrap(), [cond(CLIMBER, 14), tp(CLIMBER, 10, 2)]);
    assert_eq!(position(&sim, climber), (WALL, CellPos::new(10, 2)));
    // Down to (10, 9), then across: one down, round the corner, one up (4.8 cells).
    sim.advance(2000).unwrap();
    send(&mut sim, climber, &walk(10, 9, 14));
    sim.advance(2000).unwrap();
    send(&mut sim, climber, &walk(12, 9, 14));
    assert_eq!(sim.received(climber).unwrap(), [cond(CLIMBER, 14), cond(CLIMBER, 14)]);
    assert_eq!(position(&sim, climber), (WALL, CellPos::new(12, 9)));
}

/// Council R1-9: after a rest the walk is measured from where the client is expected along its last walk, a straight
/// line; a walk that went round a thick wall's foot puts that cell deep inside the wall, where no way starts. The walk
/// is then measured from the player's cell, so the honest walk on is accepted.
#[test]
fn after_a_rest_an_expected_cell_inside_a_wall_falls_back_to_the_players_cell() {
    let mut sim = crate::support::wall_game();
    let [climber] = enter(&mut sim, &[THICK_CLIMBER])[..] else {
        unreachable!()
    };
    // Round the wall's foot: (9, 4) to (13, 4), 714 ms by the straight line, 8.8 cells by the way.
    send(&mut sim, climber, &walk(13, 4, 14));
    assert_eq!(position(&sim, climber), (THICK_WALL, CellPos::new(13, 4)));
    sim.advance(300).unwrap();
    send(&mut sim, climber, "rest 1 1 6");
    send(&mut sim, climber, "rest 1 1 6");
    sim.advance(50).unwrap();
    let expected = system_movement::walk::expected_start(player(&sim, climber), CellPos::new(13, 4), sim.now());
    assert_eq!(expected, CellPos::new(11, 4), "the middle of the wall");
    sim.received(climber).unwrap();
    send(&mut sim, climber, &walk(15, 4, 14));
    assert_eq!(sim.received(climber).unwrap(), [cond(THICK_CLIMBER, 14)]);
    assert_eq!(position(&sim, climber), (THICK_WALL, CellPos::new(15, 4)));
}
