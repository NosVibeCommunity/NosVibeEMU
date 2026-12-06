//! `ptctl`, `say_p`, and the mates' `rest` and `dir` (`entities.md` §5).

use crate::support::{TOWN, enter, game, hero, mate_of, send, team, with};
use game_api::CompanionRef;

/// `ptctl` moves the player's own mates: the owner gets each one's `cond`, the others their `mv 2`. A cell more than
/// 20 cells (octile) away, a blocked cell, or another player's mate: nothing moves.
#[test]
fn ptctl_moves_the_mates_after_the_checks() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, TOWN, (5, 5), team()));
    let (two, _) = enter(&mut sim, hero(2, TOWN, (8, 5), Vec::new()));
    sim.received(one).unwrap();
    let (partner, _) = mate_of(&sim, 0, 1, CompanionRef::partner(0)).unwrap();
    let (pet, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();

    let lines = send(&mut sim, one, &[&format!("ptctl 1 2 {partner} 3 7 {pet} 7 7")]);
    assert_eq!(
        lines,
        [format!("cond 2 {partner} 0 0 10"), format!("cond 2 {pet} 0 0 10")]
    );
    assert_eq!(
        with(&sim.received(two).unwrap(), "mv "),
        [format!("mv 2 {partner} 3 7 10"), format!("mv 2 {pet} 7 7 10")]
    );
    assert_eq!(
        mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap().1,
        content::CellPos::new(7, 7)
    );

    // 21 cells away: refused (the owner still gets the `cond`).
    let lines = send(&mut sim, one, &[&format!("ptctl 1 1 {pet} 28 7")]);
    assert_eq!(lines, [format!("cond 2 {pet} 0 0 10")]);
    assert!(sim.received(two).unwrap().is_empty());
    assert_eq!(
        mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap().1,
        content::CellPos::new(7, 7)
    );

    // Another player's order for Hero1's mate: nothing.
    assert!(send(&mut sim, two, &[&format!("ptctl 1 1 {pet} 8 7")]).is_empty());
    assert!(sim.received(one).unwrap().is_empty());
}

/// `say_p`: the mate's line to the map, the owner included, cut at 60 characters; another player's mate: nothing.
#[test]
fn say_p_speaks_for_the_mate() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, TOWN, (5, 5), team()));
    let (two, _) = enter(&mut sim, hero(2, TOWN, (8, 5), Vec::new()));
    sim.received(one).unwrap();
    let (pet, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();
    let long = "x".repeat(70);
    let lines = send(&mut sim, one, &[&format!("say_p {pet} {long}")]);
    assert_eq!(lines, [format!("say 2 {pet} 2 {}", "x".repeat(60))]);
    assert_eq!(sim.received(two).unwrap(), lines);
    assert!(send(&mut sim, two, &[&format!("say_p {pet} hello")]).is_empty());
}

/// `rest` with a mate entry sits it down (a toggle; after the player's own entry, as the player), `rest 2` to the
/// map; `dir` with a mate entry turns it.
#[test]
fn rest_and_dir_for_a_mate() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, hero(1, TOWN, (5, 5), team()));
    let (two, _) = enter(&mut sim, hero(2, TOWN, (8, 5), Vec::new()));
    sim.received(one).unwrap();
    let (partner, _) = mate_of(&sim, 0, 1, CompanionRef::partner(0)).unwrap();
    let (pet, _) = mate_of(&sim, 0, 1, CompanionRef::pet(0)).unwrap();

    let lines = send(&mut sim, one, &[&format!("rest 1 2 {pet}")]);
    assert_eq!(lines, [format!("rest 2 {pet} 1")]);
    let lines = send(&mut sim, one, &[&format!("rest 3 1 1 2 {pet} 2 {partner}")]);
    assert_eq!(
        lines,
        [
            "rest 1 1 1".to_owned(),
            format!("rest 2 {pet} 1"),
            format!("rest 2 {partner} 1")
        ]
    );
    sim.received(two).unwrap();
    assert!(send(&mut sim, two, &[&format!("rest 1 2 {pet}")]).is_empty());

    let lines = send(&mut sim, one, &[&format!("dir 4 2 {pet}")]);
    assert_eq!(lines, [format!("dir 2 {pet} 4")]);
    assert_eq!(sim.received(two).unwrap(), lines);
}
