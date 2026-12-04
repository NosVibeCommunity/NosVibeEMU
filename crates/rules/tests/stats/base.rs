//! The class and level base (`docs/spec/stats/sheet.md` §2; decision D63): the reference server's formula, evaluated
//! by hand on the synthetic content's invented constants, and the level-1 table of `docs/spec/world/entry.md` §2
//! reproduced on the full content (a fact of the real constants, which only the content repository holds).

use crate::stats::support::{TestGear, full_content, sheet, sheet_on, synthetic};
use content::{AttackKind, Content};
use ids::Class;
use rules::stats::{BaseStats, HitKind, base, base_hp, base_mp, class_kinds, window};

const CLASSES: [Class; 5] = [
    Class::Adventurer,
    Class::Swordsman,
    Class::Archer,
    Class::Mage,
    Class::MartialArtist,
];

/// The `sc` line of a sheet's window on `content`, as `presence` writes it today.
fn sc(content: &Content, class: Class, level: u8) -> String {
    let w = window(&sheet_on(content, class, level, &TestGear::default()));
    let numbers = [
        i32::from(w.main.kind),
        i32::from(w.main.upgrade),
        w.main.min,
        w.main.max,
        w.main.hit,
        w.main.crit_chance,
        w.main.crit_damage,
        i32::from(w.secondary.kind),
        i32::from(w.secondary.upgrade),
        w.secondary.min,
        w.secondary.max,
        w.secondary.hit,
        w.secondary.crit_chance,
        w.secondary.crit_damage,
        i32::from(w.armor_upgrade),
        w.melee_defence,
        w.melee_dodge,
        w.ranged_defence,
        w.ranged_dodge,
        w.magic_defence,
        w.resistances[0],
        w.resistances[1],
        w.resistances[2],
        w.resistances[3],
    ];
    let mut line = String::from("sc");
    for n in numbers {
        line.push_str(&format!(" {n}"));
    }
    line
}

/// Evidence: `docs/spec/world/entry.md` §2, "`sc` before stat sheets" (plan D29): the golden lines of a level-1
/// character of each class with nothing worn. The formula and the full content's `classes.toml` must give them
/// unchanged; it runs when the machine has the full content (`NOSVIBE_FULL_CONTENT`).
#[test]
fn the_level_1_table_of_world_entry_comes_out_of_the_formula() {
    let Some(content) = full_content() else {
        println!("NOSVIBE_FULL_CONTENT is not set: the level-1 table was not checked");
        return;
    };
    let expected = [
        (
            Class::Adventurer,
            "sc 0 0 10 10 10 0 0 1 0 10 10 10 0 0 0 5 10 5 10 5 0 0 0 0",
        ),
        (
            Class::Swordsman,
            "sc 0 0 10 10 25 0 0 1 0 10 10 20 0 0 0 5 10 5 10 5 0 0 0 0",
        ),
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
    for (class, line) in expected {
        assert_eq!(sc(content, class, 1), line, "{class:?}");
    }
}

/// Reference server: a level-1 character has 221 HP and 60 MP whatever its class (the curves' level is 1 for every
/// modifier at level 1), and its class's base speed (`world.toml`).
#[test]
fn a_level_1_character_has_221_hp_60_mp_and_its_class_speed() {
    for (class, speed) in CLASSES.into_iter().zip([14, 14, 15, 13, 14]) {
        let w = window(&sheet(class, 1, &TestGear::default()));
        assert_eq!((w.hp_max, w.mp_max, w.speed), (221, 60, speed), "{class:?}");
    }
}

/// The formula at level 80 for the synthetic swordsman (growth melee 7, ranged 3, magic 0; hit rate +12 melee; HP
/// modifier 6), evaluated by hand from the reference server's base statistic: `g(r) = 80 + 9 + ⌊79 × r / 10⌋`.
#[test]
fn a_swordsman_of_level_80_grows_by_the_reference_formula() {
    let constants = synthetic().classes().get(Class::Swordsman).unwrap();
    let stats = base(80, constants);
    // g(7) = 89 + 55 = 144; g(3) = 89 + 23 = 112; g(0) = 89.
    assert_eq!(
        stats,
        BaseStats {
            attack: [144, 112, 89],
            // Melee hit rate grows with the ranged rate (reference server): 112 + 12; ranged twice that.
            hit: [124, 224],
            defence: [72, 56, 44],
            dodge: [112, 112],
            // HP: x = 80 + ⌊79 × 6 / 10⌋ = 127, ⌊127² / 2 + 15.5 × 127 + 205⌋ = 10,238.
            hp: 10_238,
            // MP: x = 80, ⌊9.25 × 80 + 50.75⌋ = 790, k = 18, m = 78 mod 4 = 2: 790 + 19 × 2 × 39 = 2,272.
            mp: 2_272,
        }
    );
}

/// The HP and MP curves at their edges: level 1 (the MP curve's negative remainder), the first levels, and a mage's
/// MP at 99 (modifier 8: x = 99 + ⌊98 × 8 / 10⌋ = 177).
#[test]
fn the_hp_and_mp_curves_follow_the_reference_server_at_their_edges() {
    assert_eq!((base_hp(1, 0), base_mp(1, 0)), (221, 60));
    // x = 2: ⌊2 + 31 + 205⌋ = 238; ⌊18.5 + 50.75⌋ = 69, k = −1: no step yet.
    assert_eq!((base_hp(2, 0), base_mp(2, 0)), (238, 69));
    // x = 6: ⌊9.25 × 6 + 50.75⌋ = 106, k = 0, m = 0: + 1 × 2 × 1.
    assert_eq!(base_mp(6, 0), 108);
    // x = 177: ⌊1,637.25 + 50.75⌋ = 1,688, k = 42, m = 175 mod 4 = 3: + 43 × 2 × 88 = 7,568.
    assert_eq!(base_mp(99, 8), 9_256);
    // x = 99: (99² + 31 × 99 + 410) / 2.
    assert_eq!(base_hp(99, 0), 6_640);
    // Modifier 3 at level 11: x = 11 + ⌊10 × 3 / 10⌋ = 14.
    assert_eq!(base_hp(11, 3), base_hp(14, 0));
}

/// Reference server: which damage and hit rate each class's two weapons read.
#[test]
fn each_class_reads_its_own_attack_kinds() {
    use AttackKind::{Magic, Melee, Ranged};
    let kinds = CLASSES.map(|class| {
        let k = class_kinds(class);
        (k.main, k.main_hit, k.secondary, k.secondary_hit)
    });
    assert_eq!(
        kinds,
        [
            (Melee, HitKind::Melee, Ranged, HitKind::Melee),
            (Melee, HitKind::Melee, Ranged, HitKind::Ranged),
            (Ranged, HitKind::Ranged, Melee, HitKind::Melee),
            (Magic, HitKind::Concentration, Ranged, HitKind::Ranged),
            (Melee, HitKind::Melee, Ranged, HitKind::Melee),
        ]
    );
}

/// The base is recorded as contributions of the base source, one per non-zero value, so the API lists it: the
/// synthetic archer's ranged attack at level 1 is `g(7) = 10` plus its own 35.
#[test]
fn the_base_is_listed_as_its_own_source() {
    let sheet = sheet(Class::Archer, 1, &TestGear::default());
    let attack = rules::stats::Target::Stat(effects::StatId::AttackFlatRanged);
    let sources: Vec<_> = sheet.sources_of(attack).collect();
    assert_eq!(sources.len(), 1);
    assert_eq!(sources[0].value, 45);
    assert_eq!(sources[0].source.kind_name(), "base");
}
