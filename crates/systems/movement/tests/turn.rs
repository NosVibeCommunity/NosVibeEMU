//! Turning (`docs/spec/world/movement.md` §4).

use crate::support::{SWORDSMAN, WATCHER, enter, game, player, refused, send, with_probe};

#[test]
fn dir_turns_the_player_for_the_whole_map_to_see() {
    let mut sim = game(1);
    let [turner, watcher] = enter(&mut sim, &[SWORDSMAN, WATCHER])[..] else {
        unreachable!()
    };
    send(&mut sim, turner, "dir 6 1 2");
    assert_eq!(player(&sim, turner).direction, 6);
    assert_eq!(sim.received(turner).unwrap(), ["dir 1 2 6"]);
    assert_eq!(sim.received(watcher).unwrap(), ["dir 1 2 6"]);
    // The last direction, 7, is one.
    send(&mut sim, turner, "dir 7 1 2");
    assert_eq!(sim.received(watcher).unwrap(), ["dir 1 2 7"]);
}

#[test]
fn a_newcomer_sees_the_player_facing_its_direction() {
    let mut sim = game(1);
    let [turner] = enter(&mut sim, &[SWORDSMAN])[..] else {
        unreachable!()
    };
    send(&mut sim, turner, "dir 5 1 2");
    let watcher = sim.enter(crate::support::login(WATCHER)).unwrap();
    let lines = sim.received(watcher).unwrap();
    let seen = lines
        .iter()
        .find(|line| line.starts_with("in 1 Hero2 "))
        .expect("the newcomer sees the turner");
    // `in` field 7 is the direction.
    assert_eq!(seen.split(' ').nth(7), Some("5"), "{seen}");
}

#[test]
fn a_direction_past_7_another_entity_or_another_player_is_ignored() {
    let mut sim = game(1);
    let [turner, watcher] = enter(&mut sim, &[SWORDSMAN, WATCHER])[..] else {
        unreachable!()
    };
    // Past the last direction; another player; a mate (none in this phase); a monster; an object.
    for line in ["dir 8 1 2", "dir 3 1 4", "dir 3 2 7", "dir 3 3 7", "dir 3 9 7"] {
        send(&mut sim, turner, line);
    }
    assert_eq!(refused(&sim), 5);
    assert_eq!(player(&sim, turner).direction, 2);
    assert_eq!(sim.received(turner).unwrap(), Vec::<String>::new());
    assert_eq!(sim.received(watcher).unwrap(), Vec::<String>::new());
}

#[test]
fn an_invisible_game_master_does_not_turn() {
    let mut sim = with_probe();
    let [turner, watcher] = enter(&mut sim, &[SWORDSMAN, WATCHER])[..] else {
        unreachable!()
    };
    send(&mut sim, turner, "hide");
    send(&mut sim, turner, "dir 6 1 2");
    assert_eq!(player(&sim, turner).direction, 2);
    assert_eq!(sim.received(turner).unwrap(), Vec::<String>::new());
    assert_eq!(sim.received(watcher).unwrap(), Vec::<String>::new());
}
