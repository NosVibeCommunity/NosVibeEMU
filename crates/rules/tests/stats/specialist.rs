//! A transformed player's card on its sheet (task 6.3, D110; `docs/spec/stats/sheet.md` §3.6,
//! `docs/spec/specialists/points.md`), on the synthetic `specialists.toml`: free points from level 2 (3 per level) and
//! by upgrade (2 per upgrade), every kind capped at 20; attack costs 1 point per level to 5, 2 to 15, 3 to 45;
//! attack's effect 4 per level to 10, 6 to 20; the bonuses at levels 1, 5 and 10. Card 50 (swordsman, fire 5,
//! shadow 3, speed 2, neutral) and 1051 (archer, fire 10, speed 1, fire).

use crate::stats::support::{TestGear, Worn, items, sheet, sheet_on, synthetic, with};
use content::{Element, PointKind};
use effects::{Bucket, StatId};
use ids::{Class, EquipSlot};
use rules::stats::{ProfileField, Source, SpecialistPart, Target, effective_levels, free_points};

const CARD: u32 = 50;
const FIRE_CARD: u32 = 1051;

fn card(level: u8, points: [u16; 4]) -> TestGear {
    TestGear::wearing([Worn::new(EquipSlot::Specialist, CARD)]).transformed(level, points)
}

/// The sum of a target's contributions from the card's `part`.
fn from(sheet: &rules::stats::StatSheet, target: Target, part: SpecialistPart) -> i32 {
    sheet
        .sources_of(target)
        .filter(|c| matches!(c.source, Source::Specialist { part: p, .. } if p == part))
        .map(|c| c.value)
        .sum()
}

/// D76 kept: untransformed the card adds nothing; transformed it adds its definition (resistances, speed).
///
/// Source: reference server, the resistances and speed of the card while transformed (`UseSp`).
#[test]
fn transformed_the_card_adds_its_resistances_and_speed() {
    let worn = TestGear::wearing([Worn::new(EquipSlot::Specialist, CARD)]);
    let bare = sheet(Class::Swordsman, 20, &TestGear::default());
    assert_eq!(sheet(Class::Swordsman, 20, &worn), bare, "untransformed: nothing");
    let transformed = sheet(Class::Swordsman, 20, &card(1, [0; 4]));
    assert_eq!(transformed.defence().resistances, [5, 0, 0, 3]);
    assert_eq!(transformed.total(StatId::MoveSpeedFlat), 2);
    assert_eq!(
        from(
            &transformed,
            Target::Stat(StatId::ResistanceFire),
            SpecialistPart::Definition
        ),
        5
    );
    assert!(transformed.specialist().is_some());
    assert!(bare.specialist().is_none());
}

/// The free points: `max(0, level − 2) × 3` from the level, the upgrade's row; each part its own contribution.
///
/// Source: reference server, a card's points (`SpPointsBasic`: the level's, then the upgrade's).
#[test]
fn the_free_points_come_from_the_level_and_the_upgrade() {
    let rules = synthetic().specialists();
    assert_eq!(free_points(rules, 1, 0, [0; 4]), 0, "below the first level that gives");
    assert_eq!(free_points(rules, 2, 0, [0; 4]), 0, "the first level gives none");
    assert_eq!(free_points(rules, 3, 0, [0; 4]), 3);
    assert_eq!(free_points(rules, 10, 3, [0; 4]), 24 + 6);
    assert_eq!(free_points(rules, 10, 15, [0; 4]), 24 + 30, "+15");
    assert_eq!(free_points(rules, 10, 3, [10, 5, 0, 1]), 14, "less what it spent");
    assert_eq!(free_points(rules, 3, 0, [10, 0, 0, 0]), 0, "never below 0");
    let gear = TestGear::wearing([Worn::new(EquipSlot::Specialist, CARD).upgrade(3)]).transformed(10, [0; 4]);
    let sheet = sheet(Class::Swordsman, 20, &gear);
    let free = Target::Profile(ProfileField::SpecialistFreePoints);
    assert_eq!(sheet.profile(ProfileField::SpecialistFreePoints), 30);
    assert_eq!(from(&sheet, free, SpecialistPart::Level), 24);
    assert_eq!(from(&sheet, free, SpecialistPart::Upgrade), 6);
}

/// Each cost table's boundaries: the last point of a row, the first of the next, a point short of a level, past the
/// last row; the cap; what the sheet adds and a level below 0.
///
/// Source: reference server, the points turned into a level (`SlPoint`), capped by the upgrade (100 up to +15).
#[test]
fn spent_points_buy_levels_by_each_cost_table() {
    let rules = synthetic().specialists();
    let attack = |points| effective_levels(rules, 0, [points, 0, 0, 0], [0; 4])[0];
    assert_eq!(attack(0), 0);
    assert_eq!(attack(5), 5, "the first row's last point");
    assert_eq!(attack(6), 5, "a point short of the next level");
    assert_eq!(attack(7), 6);
    assert_eq!(attack(15), 10, "the second row's last point");
    assert_eq!(attack(17), 10);
    assert_eq!(attack(18), 11);
    assert_eq!(attack(45), 20);
    assert_eq!(attack(400), 20, "past the last row and capped");
    let defence = |points| effective_levels(rules, 0, [0, points, 0, 0], [0; 4])[1];
    assert_eq!((defence(5), defence(7), defence(25)), (5, 6, 15));
    let element = |points| effective_levels(rules, 0, [0, 0, points, 0], [0; 4])[2];
    assert_eq!((element(10), element(12), element(30)), (10, 11, 20));
    let hp = |points| effective_levels(rules, 0, [0, 0, 0, points], [0; 4])[3];
    assert_eq!((hp(5), hp(8), hp(35)), (5, 6, 15));
    assert_eq!(
        effective_levels(rules, 0, [45, 0, 0, 0], [3, 0, 0, 0])[0],
        20,
        "the sheet's points past the cap"
    );
    assert_eq!(
        effective_levels(rules, 0, [15, 0, 0, 0], [3, 0, 0, 0])[0],
        13,
        "the sheet's points add levels"
    );
    assert_eq!(
        effective_levels(rules, 0, [2, 0, 0, 0], [-5, 0, 0, 0])[0],
        0,
        "never below 0"
    );
}

/// What a level gives at the effect table's boundaries, and the bonuses from their levels on.
///
/// Source: reference server, the attack's tiered damage on both damages, the bonuses of each kind's levels.
#[test]
fn attack_levels_give_tiered_damage_and_bonuses() {
    // The points that buy each level tested (1 a level to 5, then 2 a level).
    let points = |level: u16| match level {
        10 => 15,
        11 => 18,
        _ => level,
    };
    let at = |level: u16| sheet(Class::Swordsman, 20, &card(30, [points(level), 0, 0, 0]));
    let attack = |level| {
        from(
            &at(level),
            Target::Stat(StatId::AttackFlatAll),
            SpecialistPart::Points {
                kind: PointKind::Attack,
            },
        )
    };
    assert_eq!(attack(4), 16);
    assert_eq!(attack(10), 40, "the first row's last level");
    assert_eq!(attack(11), 46, "the next row from its base");
    let ten = at(10);
    let bonus = |level| {
        from(
            &ten,
            Target::Stat(StatId::AttackFlatAll),
            SpecialistPart::Bonus {
                kind: PointKind::Attack,
                level,
            },
        )
    };
    assert_eq!((bonus(1), bonus(5), bonus(10)), (5, 0, 5), "damage at 1 and 10");
    let total = |sheet: &rules::stats::StatSheet, part| from(sheet, Target::Stat(StatId::HitFlatMelee), part);
    assert_eq!(
        total(
            &ten,
            SpecialistPart::Bonus {
                kind: PointKind::Attack,
                level: 5
            }
        ),
        10,
        "hit rate at 5 (melee and ranged)"
    );
    assert_eq!(
        ten.sources_of(Target::Stat(StatId::HitFlatAll)).count(),
        0,
        "not a mage's concentration"
    );
    assert_eq!(
        from(
            &ten,
            Target::Bucket(Bucket::PhysicalCritDamage),
            SpecialistPart::Bonus {
                kind: PointKind::Attack,
                level: 10
            }
        ),
        10
    );
    let four = at(4);
    assert_eq!(
        from(
            &four,
            Target::Stat(StatId::CritChance),
            SpecialistPart::Bonus {
                kind: PointKind::Attack,
                level: 5
            }
        ),
        0,
        "level 4: not yet"
    );
    // The bare attack and the transformed one differ by the effect and the bonuses: 40 + 5 + 5.
    let bare = sheet(Class::Swordsman, 20, &card(30, [0; 4]));
    assert_eq!(ten.main().min - bare.main().min, 50);
}

/// HP and MP: the card's percent on the base first, its bonuses after it, then the other percents.
///
/// Source: reference server, the maximum HP and MP while transformed (`× (1 + p %)`, doubled above 50, then `+ Hp`).
#[test]
fn hp_and_mp_levels_raise_the_base_by_their_percent() {
    let bare = sheet(Class::Swordsman, 20, &card(30, [0; 4]));
    let base = bare.profile(ProfileField::HpBase);
    // 15 points buy HP and MP level 8 (5, then 3 points a level): 8 %.
    let gear = card(30, [0, 0, 0, 15]);
    let hp = sheet(Class::Swordsman, 20, &gear);
    let level = hp.specialist().map(|card| card.levels[3]).unwrap();
    assert_eq!(level, 8);
    assert_eq!(hp.profile(ProfileField::HpSpecialistPct), 8);
    assert_eq!(hp.vitals().hp_max - bare.vitals().hp_max, base * 108 / 100 - base);
    // Attack level 10 gives 50 HP and 50 MP after the percent.
    let both = sheet(Class::Swordsman, 20, &card(30, [15, 0, 0, 15]));
    assert_eq!(both.profile(ProfileField::HpSpecialist), 50);
    assert_eq!(
        both.vitals().hp_max - bare.vitals().hp_max,
        base * 108 / 100 - base + 50
    );
}

/// The card's element is the attacker's, its element level and bonuses the rate; with a fairy of its element the
/// fairy's rate adds.
///
/// Source: reference server, the element rate while transformed (the fairy's, the card's element level, its
/// bonuses); the card's element without a fairy is the plan's (D110).
#[test]
fn the_element_card_gives_its_element_and_its_rate() {
    let gear = TestGear::wearing([Worn::new(EquipSlot::Specialist, FIRE_CARD)]).transformed(30, [0, 0, 12, 0]);
    let fire = sheet(Class::Archer, 20, &gear);
    // Element level 11: 10 + 1 × 2 = 12; the bonus at level 1: 2.
    assert_eq!(fire.specialist().map(|card| card.levels[2]), Some(11));
    assert_eq!(fire.attack_element(), (Element::Fire, 12 + 2));
    assert_eq!(fire.fairy(), None, "no fairy for the window");
    let neutral = sheet(Class::Swordsman, 20, &card(30, [0, 0, 12, 0]));
    assert_eq!(
        neutral.attack_element().0,
        Element::Neutral,
        "a neutral card without a fairy"
    );
}

/// The sheet's `sp_points.*` (a shell option, a BCard) raise a kind's level; `sp_points.all` raises every kind.
///
/// Source: reference server, a kind's level plus the weapon shell's and the BCards' specialist points.
#[test]
fn the_sheets_specialist_points_raise_the_levels() {
    let content = with(&[(
        "items/02.toml",
        &items(&[(2000, "ring", r#"{ bcard = "49.4", first = 2 }"#)]),
    )]);
    let gear = TestGear::wearing([Worn::new(EquipSlot::Specialist, CARD), Worn::new(EquipSlot::Ring, 2000)])
        .transformed(30, [5, 0, 0, 0]);
    let sheet = sheet_on(&content, Class::Swordsman, 20, &gear);
    let card = sheet.specialist().unwrap();
    assert_eq!(card.added, [2, 2, 2, 2]);
    assert_eq!(card.levels, [7, 2, 2, 2]);
}

/// A shell option on both weapons counts once, the higher value (+15 main, +14 secondary give 15), per option; BCards
/// add to it, and both lines stay on the sheet.
///
/// Source: reference server, the specialist statistics (each `SL` shell option's highest value on the two weapons).
#[test]
fn the_weapon_shells_give_their_higher_specialist_points() {
    let shells = "[[option]]\nid = 26\ntext = 1\nranges = { c = [1, 20] }\n\n\
                  [[option]]\nid = 30\ntext = 1\nranges = { c = [1, 5] }\n";
    let content = with(&[
        (
            "items/02.toml",
            &items(&[(2000, "ring", r#"{ bcard = "49.4", first = 2 }"#)]),
        ),
        ("upgrades/shells.toml", shells),
    ]);
    // Option 26: `sp_attack`; 30: `sp_all`.
    let gear = TestGear::wearing([
        Worn::new(EquipSlot::Specialist, CARD),
        Worn::new(EquipSlot::MainWeapon, 1).shell(26, 15).shell(30, 1),
        Worn::new(EquipSlot::SecondaryWeapon, 8).shell(26, 14).shell(30, 3),
        Worn::new(EquipSlot::Ring, 2000),
    ])
    .transformed(30, [0; 4]);
    let sheet = sheet_on(&content, Class::Swordsman, 20, &gear);
    let card = sheet.specialist().unwrap();
    // attack: 15 (the higher shell) + 3 (`sp_all`'s higher) + 2 (the ring's BCard, every kind).
    assert_eq!(card.added, [20, 5, 5, 5]);
    assert_eq!(
        sheet.sources_of(Target::Stat(StatId::SpPointsAttack)).count(),
        2,
        "both shell lines are kept"
    );
}

/// The perfection values on the transformed sheet (D139), each its own contribution times `[perfection_effects]`
/// (synthetic: the reference's 10, 10, 1, 100, 1): attack the damage, defence the defences, element the rate, HP/MP
/// the maximum HP and MP, each resistance its own; a value above 50 counts as 50; untransformed nothing.
///
/// Source: reference server, the player's statistics while transformed (`SpDamage × 10`, `SpDefence × 10`,
/// `SpElement`, `SpHP × 100`, `SpFire` ... `SpDark`).
#[test]
fn the_perfection_values_add_to_the_transformed_sheet() {
    let gear = card(1, [0; 4]).perfected([2, 3, 4, 5, 6, 0, 0, 60]);
    let perfected = sheet(Class::Swordsman, 20, &gear);
    let part = |value| SpecialistPart::Perfection { value };
    assert_eq!(from(&perfected, Target::Stat(StatId::AttackFlatAll), part(0)), 20);
    assert_eq!(from(&perfected, Target::Stat(StatId::DefenceFlatAll), part(1)), 30);
    assert_eq!(from(&perfected, Target::Stat(StatId::ElementFairy), part(2)), 4);
    assert_eq!(
        from(&perfected, Target::Profile(ProfileField::HpSpecialist), part(3)),
        500
    );
    assert_eq!(
        from(&perfected, Target::Profile(ProfileField::MpSpecialist), part(3)),
        500
    );
    assert_eq!(from(&perfected, Target::Stat(StatId::ResistanceFire), part(4)), 6);
    assert_eq!(from(&perfected, Target::Stat(StatId::ResistanceWater), part(5)), 0);
    assert_eq!(
        from(&perfected, Target::Stat(StatId::ResistanceShadow), part(7)),
        50,
        "capped at 50"
    );
    // The definition's fire 5 and shadow 3 plus the perfection's.
    assert_eq!(perfected.defence().resistances, [5 + 6, 0, 0, 3 + 50]);
    let plain = sheet(Class::Swordsman, 20, &card(1, [0; 4]));
    assert_eq!(
        perfected.vitals().hp_max - plain.vitals().hp_max,
        500,
        "the HP/MP value as flat HP"
    );
    assert_eq!(perfected.vitals().mp_max - plain.vitals().mp_max, 500);
}

/// Above +15 the cap rises with the upgrade (synthetic: 21 to 24 at +16 to +19, the last band reaching +20; the
/// reference's 105 to 120) and the effect rows above the old cap count (D139).
///
/// Source: reference server, the specialist statistics (`GetSlMax`: 100 to +15, 105 at +16, ..., 120 at +19 and
/// above).
#[test]
fn above_plus_15_the_cap_rises_and_the_higher_rows_count() {
    let rules = synthetic().specialists();
    // 57 attack points buy level 24.
    let levels = |upgrade| effective_levels(rules, upgrade, [57, 0, 0, 0], [0; 4])[0];
    assert_eq!([15, 16, 18, 19, 20].map(levels), [20, 21, 23, 24, 24]);
    let gear = TestGear::wearing([Worn::new(EquipSlot::Specialist, CARD).upgrade(18)]).transformed(30, [57, 0, 0, 0]);
    let upgraded = sheet(Class::Swordsman, 20, &gear);
    let attack = SpecialistPart::Points {
        kind: PointKind::Attack,
    };
    assert_eq!(
        from(&upgraded, Target::Stat(StatId::AttackFlatAll), attack),
        130,
        "level 23: 100 + 3 × 10"
    );
}
