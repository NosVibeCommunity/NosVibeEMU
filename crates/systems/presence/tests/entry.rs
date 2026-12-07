//! The map join sequence the joiner receives (`docs/spec/world/entry.md` §2): the packets of the reference server's
//! map join, in its order, with the values of a character without items (plan D29).

use crate::support::{TOWN, character, game, headers, login, login_as, with_probe};
use content::CellPos;
use game_api::Role;
use ids::Class;

/// What a level-1 swordsman `Hero1` without items on (11, 6) of the town receives on entering, line by line: the
/// world entry's skill list (the combat system), the mate slots (the companions system), pockets (the inventory system), gold (the rewards system), specialist
/// points (the specialists system: a new character's pool, 10,000, above the synthetic table's 1,000 and kept) and quick bars
/// (combat), the map join of presence with the equipment window (the inventory system) and the levels (rewards), then the town's portals (the portals system) and its
/// NPC (the monsters system).
const HERO1_IN_TOWN: [&str; 30] = [
    "ski 0 220 221",
    "exts 0 48 48 48 0",
    "sc_p_stc 0 0",
    "inv 0",
    "inv 1",
    "inv 2",
    "inv 3",
    "inv 6",
    "inv 7",
    "gold 0 0",
    "sp 0 5000 1000 1000",
    QUICK_BAR_0,
    QUICK_BAR_1,
    "c_info Hero1 - -1 -1 - 1 0 0 0 0 1 0 0 0 0 0 0 0 0",
    "c_mode 1 1 0 0 0 0 100 0",
    "equip 0 0",
    // The rewards system's `lev` on the synthetic tables (invented); a swordsman at job level 1: 42 class points.
    "lev 1 0 1 0 100 60 0 42 0 0 10000 0",
    "stat 221 221 60 60 0 66816",
    "at 1 1 11 6 2 0 1 -1",
    "cond 1 1 0 0 14",
    "eq 1 0 0 0 0 1 -1.-1.-1.-1.-1.-1.-1.-1.-1.-1.-1 00 00",
    "c_map 0 1001 1",
    // A level-1 swordsman with nothing worn: the stat sheet on the synthetic class constants (invented).
    "sc 0 0 10 10 22 0 0 1 0 10 10 20 0 0 0 5 10 5 10 5 0 0 0 0",
    "pairy 1 1 0 0 0 0",
    "gp 22 6 2 -1 1 0",
    "gp 1 6 3 -1 2 0",
    // The synthetic town's NPC (placement 1, `spawns/1.toml`): client ID 1, full HP and MP, its dialog 100 (format 5).
    "in 2 2 1 20 2 6 100 100 100 0 0 -1 1 0 -1 @ 0 -1 0 0 0 0 0 0 0 0 0 0 0",
    // Its shop's sign (`shops/1.toml`, D135), after its `in`.
    "shop 2 1 1 0 1 Synthetic Goods",
    // The friend lists, from the realm after the entry (task 8.3, D162: always, empty too).
    "finit",
    "blinit",
];

/// The world entry's lines before the map join: `ski`, `exts`, `sc_p_stc`, the six pockets, `gold`, `sp` and the two
/// quick bars.
const WORLD_ENTRY: usize = 13;

/// An empty quick bar 0 and 1.
const QUICK_BAR_0: &str = "qslot 0 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1";
const QUICK_BAR_1: &str = "qslot 1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1 0.-1.-1";

#[test]
fn entering_an_empty_map_sends_the_map_join_and_nothing_else() {
    let mut sim = game(1);
    let a = sim.enter(login(1)).unwrap();
    assert_eq!(sim.received(a).unwrap(), HERO1_IN_TOWN);
}

#[test]
fn a_game_master_is_drawn_as_one_and_an_invisible_one_as_invisible() {
    // Presence alone (no inventory: no world entry, no `equip`; no stats: no `stat`, `cond`, `sc`).
    let mut sim = with_probe();
    let g = sim.enter(login_as(1, Role::GameMaster)).unwrap();
    let lines = sim.received(g).unwrap();
    assert_eq!(lines[0], "c_info Hero1 - -1 -1 - 1 3 0 0 0 1 0 0 0 0 0 0 0 0");
    assert_eq!(lines[2], "at 1 1 11 6 2 2 1 -1");
    assert_eq!(lines[3], "eq 1 2 0 0 0 1 -1.-1.-1.-1.-1.-1.-1.-1.-1.-1.-1 00 00");

    sim.send(g, &["hide", "go 2 5 5"]).unwrap();
    let lines = sim.received(g).unwrap();
    assert_eq!(
        headers(&lines),
        ["c_map", "mapout", "c_info", "c_mode", "at", "eq", "c_map", "pairy"]
    );
    assert_eq!(lines[2], "c_info Hero1 - -1 -1 - 1 3 0 0 0 1 0 0 0 1 0 0 0 0");
    assert_eq!(lines[4], "at 1 2 5 5 2 2 2 -1");
    assert_eq!(lines[5], "eq 1 6 0 0 0 1 -1.-1.-1.-1.-1.-1.-1.-1.-1.-1.-1 00 00");
}

#[test]
fn a_moderator_is_not_a_game_master() {
    let mut sim = game(1);
    let m = sim.enter(login_as(1, Role::Moderator)).unwrap();
    assert_eq!(sim.received(m).unwrap(), HERO1_IN_TOWN);
}

/// An adventurer's `lev` reads the adventurer's job table (160 at job level 3), at its highest job level too
/// (synthetic: 5; a need of 0) (`docs/spec/rewards/experience.md` §4, question 8).
#[test]
fn an_adventurer_needs_the_adventurer_job_experience_up_to_its_highest_job_level() {
    let mut sim = game(1);
    for (n, job_level, job_xp_max) in [(5, 3, 160), (6, 5, 0)] {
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
            format!("lev 1 0 {job_level} 0 100 {job_xp_max} 0 {} 0 0 10000 0", 2 * job_level)
        );
        assert_eq!(lines[9], "sc 0 0 10 10 10 0 0 1 0 10 10 20 0 0 0 5 10 5 10 5 0 0 0 0");
    }
}

#[test]
fn a_map_change_sends_the_leave_pair_then_the_join_of_the_new_map() {
    let mut sim = with_probe();
    let a = sim.enter(login(1)).unwrap();
    sim.received(a).unwrap();
    sim.send(a, &["go 2 5 5"]).unwrap();
    let lines = sim.received(a).unwrap();
    // Presence alone (no `equip`; no `stat`, `cond`, `sc`: the stats system's).
    assert_eq!(lines[..2], ["c_map 0 1001 0", "mapout"]);
    assert_eq!(lines[4], "at 1 2 5 5 2 0 2 -1");
    assert_eq!(lines[6], "c_map 0 1002 1");
    assert_eq!(lines[7], "pairy 1 1 0 0 0 0");
    assert_eq!(lines.len(), 8);
}
