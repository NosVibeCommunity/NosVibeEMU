//! Sitting down and standing up (`docs/spec/world/movement.md` §3).

use crate::support::{SAFE_ROOM, SWORDSMAN, WATCHER, enter, game, player, refused, send, with_probe};

#[test]
fn rest_toggles_sitting_for_the_whole_map_to_see() {
    let mut sim = game(1);
    let [sitter, watcher] = enter(&mut sim, &[SWORDSMAN, WATCHER])[..] else {
        unreachable!()
    };
    send(&mut sim, sitter, "rest 1 1 2");
    assert!(player(&sim, sitter).flags.sitting);
    assert_eq!(sim.received(sitter).unwrap(), ["rest 1 2 1"]);
    assert_eq!(sim.received(watcher).unwrap(), ["rest 1 2 1"]);
    send(&mut sim, sitter, "rest 1 1 2");
    assert!(!player(&sim, sitter).flags.sitting);
    assert_eq!(sim.received(watcher).unwrap(), ["rest 1 2 0"]);
}

#[test]
fn each_player_entry_toggles_once_and_mates_are_skipped() {
    let mut sim = game(1);
    let [sitter] = enter(&mut sim, &[SWORDSMAN])[..] else {
        unreachable!()
    };
    // The reference server toggles once per player entry, whatever the count says and whatever ID the entry names.
    send(&mut sim, sitter, "rest 2 1 2 1 2");
    assert_eq!(sim.received(sitter).unwrap(), ["rest 1 2 1", "rest 1 2 0"]);
    send(&mut sim, sitter, "rest 0 1 99");
    assert_eq!(sim.received(sitter).unwrap(), ["rest 1 2 1"]);
    // A mate (kind 2) does nothing: there are none in this phase.
    send(&mut sim, sitter, "rest 1 2 7");
    assert_eq!(sim.received(sitter).unwrap(), Vec::<String>::new());
    assert!(player(&sim, sitter).flags.sitting);
    assert_eq!(refused(&sim), 0);
}

#[test]
fn a_rest_that_does_not_read_is_dropped() {
    let mut sim = game(1);
    let [sitter] = enter(&mut sim, &[SWORDSMAN])[..] else {
        unreachable!()
    };
    for line in ["rest", "rest 1 1", "rest 4 1 2 1 2 1 2 1 2", "rest 1 5 2"] {
        send(&mut sim, sitter, line);
    }
    assert_eq!(refused(&sim), 4);
    assert!(!player(&sim, sitter).flags.sitting);
    assert_eq!(sim.received(sitter).unwrap(), Vec::<String>::new());
}

#[test]
fn a_newcomer_sees_a_sitting_player_sitting() {
    let mut sim = game(1);
    let [sitter] = enter(&mut sim, &[SWORDSMAN])[..] else {
        unreachable!()
    };
    send(&mut sim, sitter, "rest 1 1 2");
    let watcher = sim.enter(crate::support::login(WATCHER)).unwrap();
    let lines = sim.received(watcher).unwrap();
    let seen = lines
        .iter()
        .find(|line| line.starts_with("in 1 Hero2 "))
        .expect("the newcomer sees the sitter");
    // `in` field 16 is `sitting`.
    assert_eq!(seen.split(' ').nth(16), Some("1"), "{seen}");
}

#[test]
fn leaving_the_map_stands_the_player_up() {
    let mut sim = with_probe();
    let [sitter] = enter(&mut sim, &[SWORDSMAN])[..] else {
        unreachable!()
    };
    send(&mut sim, sitter, "rest 1 1 2");
    send(&mut sim, sitter, &format!("go {} 3 3", SAFE_ROOM.get()));
    let row = player(&sim, sitter);
    assert_eq!(row.location().map(|at| at.map), Some(SAFE_ROOM));
    assert!(!row.flags.sitting);
}

#[test]
fn an_invisible_game_masters_rest_reaches_only_itself() {
    let mut sim = with_probe();
    let [sitter, watcher] = enter(&mut sim, &[SWORDSMAN, WATCHER])[..] else {
        unreachable!()
    };
    send(&mut sim, sitter, "hide");
    send(&mut sim, sitter, "rest 1 1 2");
    assert_eq!(sim.received(sitter).unwrap(), ["rest 1 2 1"]);
    assert_eq!(sim.received(watcher).unwrap(), Vec::<String>::new());
}
