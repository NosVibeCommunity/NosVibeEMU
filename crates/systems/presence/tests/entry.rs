//! The map join sequence the joiner receives (`docs/spec/world/entry.md` §2): the packets of the reference server's
//! map join, in its order, with the values of a character without items (plan D29).

use crate::support::{FIELD, TOWN, character, game, headers, login, login_as, with_probe};
use content::CellPos;
use game_api::Role;
use ids::Class;

/// What a level-1 swordsman `Hero1` without items on (11, 6) of the town receives on entering, line by line: the
/// world entry's pockets (the inventory system), the map join of presence with the equipment window (the inventory
/// system), then the town's portals (the portals system).
const HERO1_IN_TOWN: [&str; 20] = [
    "exts 0 48 48 48 0",
    "inv 0",
    "inv 1",
    "inv 2",
    "inv 3",
    "inv 6",
    "inv 7",
    "c_info Hero1 - -1 -1 - 1 0 0 0 0 1 0 0 0 0 0 0 0 0",
    "c_mode 1 1 0 0 0 0 100 0",
    "equip 0 0",
    "lev 1 0 1 0 300 14500 0 0 0 0 1068540 0",
    "stat 221 221 60 60 0 0",
    "at 1 1 11 6 2 0 1 -1",
    "cond 1 1 0 0 14",
    "eq 1 0 0 0 0 1 -1.-1.-1.-1.-1.-1.-1.-1.-1.-1.-1 00 00",
    "c_map 0 1001 1",
    "sc 0 0 10 10 25 0 0 1 0 10 10 20 0 0 0 5 10 5 10 5 0 0 0 0",
    "pairy 1 1 0 0 0 0",
    "gp 22 6 2 -1 1 0",
    "gp 1 6 3 -1 2 0",
];

/// The world entry's lines before the map join: `exts` and the six pockets.
const WORLD_ENTRY: usize = 7;

#[test]
fn entering_an_empty_map_sends_the_map_join_and_nothing_else() {
    let mut sim = game(1);
    let a = sim.enter(login(1)).unwrap();
    assert_eq!(sim.received(a).unwrap(), HERO1_IN_TOWN);
}

#[test]
fn a_game_master_is_drawn_as_one_and_an_invisible_one_as_invisible() {
    // Presence alone (no inventory: no world entry, no `equip`).
    let mut sim = with_probe();
    let g = sim.enter(login_as(1, Role::GameMaster)).unwrap();
    let lines = sim.received(g).unwrap();
    assert_eq!(lines[0], "c_info Hero1 - -1 -1 - 1 3 0 0 0 1 0 0 0 0 0 0 0 0");
    assert_eq!(lines[4], "at 1 1 11 6 2 2 1 -1");
    assert_eq!(lines[6], "eq 1 2 0 0 0 1 -1.-1.-1.-1.-1.-1.-1.-1.-1.-1.-1 00 00");

    sim.send(g, &["hide", "go 2 5 5"]).unwrap();
    let lines = sim.received(g).unwrap();
    assert_eq!(
        headers(&lines),
        [
            "c_map", "mapout", "c_info", "c_mode", "lev", "stat", "at", "cond", "eq", "c_map", "sc", "pairy"
        ]
    );
    assert_eq!(lines[2], "c_info Hero1 - -1 -1 - 1 3 0 0 0 1 0 0 0 1 0 0 0 0");
    assert_eq!(lines[6], "at 1 2 5 5 2 2 2 -1");
    assert_eq!(lines[8], "eq 1 6 0 0 0 1 -1.-1.-1.-1.-1.-1.-1.-1.-1.-1.-1 00 00");
}

#[test]
fn a_moderator_is_not_a_game_master() {
    let mut sim = game(1);
    let m = sim.enter(login_as(1, Role::Moderator)).unwrap();
    assert_eq!(sim.received(m).unwrap(), HERO1_IN_TOWN);
}

#[test]
fn an_adventurer_needs_the_adventurer_job_experience_below_job_level_20() {
    let mut sim = game(1);
    for (n, job_level, job_xp_max) in [(5, 19, 2200), (6, 20, 14_500)] {
        let adventurer = testkit::sim::CharacterRecord {
            class: Class::Adventurer,
            job_level,
            ..character(n, TOWN, CellPos::new(12, 2))
        };
        sim.store_mut().insert(adventurer);
        let session = sim.enter(login(n)).unwrap();
        let lines = sim.received(session).unwrap();
        let lines = &lines[WORLD_ENTRY..];
        assert_eq!(
            lines[3],
            format!("lev 1 0 {job_level} 0 300 {job_xp_max} 0 0 0 0 1068540 0")
        );
        assert_eq!(lines[9], "sc 0 0 10 10 10 0 0 1 0 10 10 10 0 0 0 5 10 5 10 5 0 0 0 0");
    }
}

/// Plan D29: `sc` carries the reference server's statistics of a level-1 character of the class without items (its
/// base statistic formula at level 1 with the class bonuses; `entry.md` §2), whatever the level.
#[test]
fn the_statistics_window_carries_the_level_one_statistics_of_the_class() {
    let mut sim = game(1);
    let cases = [
        (
            Class::Archer,
            "sc 1 0 60 60 35 0 0 0 0 10 10 25 0 0 0 5 20 5 20 5 0 0 0 0",
        ),
        (
            Class::Mage,
            "sc 2 0 10 10 0 0 0 1 0 10 10 20 0 0 0 5 20 25 10 5 0 0 0 0",
        ),
        (
            Class::MartialArtist,
            "sc 0 0 10 10 10 0 0 0 0 30 30 10 0 0 0 5 30 15 20 5 0 0 0 0",
        ),
    ];
    for (n, (class, sc)) in (5..).zip(cases) {
        sim.store_mut().insert(testkit::sim::CharacterRecord {
            class,
            level: 40,
            ..character(n, FIELD, CellPos::new(3, 3))
        });
        let session = sim.enter(login(n)).unwrap();
        let lines = sim.received(session).unwrap();
        assert_eq!(lines[WORLD_ENTRY + 9], sc, "{class:?}");
    }
}

#[test]
fn a_map_change_sends_the_leave_pair_then_the_join_of_the_new_map() {
    let mut sim = with_probe();
    let a = sim.enter(login(1)).unwrap();
    sim.received(a).unwrap();
    sim.send(a, &["go 2 5 5"]).unwrap();
    let lines = sim.received(a).unwrap();
    // Presence alone (no `equip`).
    assert_eq!(lines[..2], ["c_map 0 1001 0", "mapout"]);
    assert_eq!(lines[6], "at 1 2 5 5 2 0 2 -1");
    assert_eq!(lines[9], "c_map 0 1002 1");
    assert_eq!(lines[11], "pairy 1 1 0 0 0 0");
    assert_eq!(lines.len(), 12);
}
