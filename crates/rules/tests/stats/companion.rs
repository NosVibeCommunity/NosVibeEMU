//! A companion's base (`rules::stats::companion_*`, `docs/spec/companions/stats.md`): the reference server's battle
//! entity algorithm as its mates call it. The expected values were computed by an emulation of the reference server's
//! own functions in its arithmetic (binary floating point, the decimal of `10.0 / k` with 15 significant digits, a
//! decimal division), on invented constants: a pet and a partner of each attack kind at levels on the edges of the
//! HP curve's decimal steps, and the fixed race.

use content::{AddedDefence, AttackKind, ByAttack, Decimal, HpCurve, MeleeRanged, MpCurve, RaceStats};
use rules::stats::{CompanionBase, CompanionMonster, Growth, companion_base, companion_kinds, curve_growth};

/// Ten-thousandths of a decimal written with four places.
const fn dec(ten_thousandths: i64) -> Decimal {
    Decimal::from_ten_thousandths(ten_thousandths)
}

/// An invented race row.
fn race() -> RaceStats {
    RaceStats {
        race: 0,
        hp: HpCurve {
            a: 2,
            b: 3,
            c: 150,
            fixed: None,
        },
        mp: MpCurve {
            d: dec(407_500),
            a: -2,
            g: 3,
            z: 1,
            fixed: None,
        },
        attack: ByAttack {
            melee: [31, 4],
            ranged: [28, 1],
            magic: [36, -2],
        },
        hit_rate: MeleeRanged {
            melee: [24, 2],
            ranged: [30, 0],
        },
        dodge: [27, 1],
        defence_base: ByAttack {
            melee: dec(145_000),
            ranged: dec(120_000),
            magic: dec(174_000),
        },
        defence_growth: ByAttack {
            melee: dec(550_000),
            ranged: dec(450_000),
            magic: dec(800_000),
        },
    }
}

/// An invented monster of level 20: HP growth 4 (with the race's 2: `k = 6`, the decimal edge), ranged-dodge 3, MP
/// 7 (with the race's −2: 5).
fn monster(kind: AttackKind) -> CompanionMonster {
    CompanionMonster {
        level: 20,
        kind: Some(kind),
        weapon_level: 22,
        weapon_info: 4,
        damage: [5, -3],
        hit_rate: 6,
        crit: [3, 10],
        armour_level: 18,
        defence: AddedDefence {
            melee: 2,
            ranged: -4,
            magic: 0,
            dodge: 5,
        },
        hp: 30,
        mp: -10,
        growth: Growth {
            melee_hp: 4,
            ranged_dodge: 3,
            magic_mp: 7,
        },
    }
}

/// Partner, level, HP, MP, damage, hit rate, defences, dodge.
type Row = (bool, u8, i32, i32, [i32; 2], i32, [i32; 3], i32);

const MELEE: &[Row] = &[
    (false, 1, 199, 47, [28, 22], 27, [22, 16, 23], 45),
    (false, 6, 360, 113, [54, 54], 54, [37, 31, 39], 72),
    (false, 11, 604, 219, [81, 85], 82, [51, 46, 54], 99),
    (false, 20, 1234, 460, [129, 141], 131, [76, 72, 84], 147),
    (false, 50, 4762, 1945, [289, 329], 296, [161, 161, 179], 309),
    (false, 110, 18730, 7952, [609, 705], 626, [331, 339, 370], 633),
    (true, 1, 199, 47, [10, 10], 10, [5, 5, 5], 10),
    (true, 6, 360, 113, [17, 17], 16, [8, 8, 9], 16),
    (true, 11, 604, 219, [24, 24], 23, [12, 11, 13], 23),
    (true, 20, 1234, 460, [36, 36], 34, [18, 17, 21], 34),
    (true, 50, 4762, 1945, [78, 78], 73, [39, 36, 46], 73),
    (true, 110, 18730, 7952, [162, 162], 151, [81, 75, 97], 151),
];

const RANGED: &[Row] = &[
    (false, 1, 199, 47, [25, 19], 34, [22, 16, 23], 45),
    (false, 30, 2154, 842, [167, 189], 224, [104, 102, 115], 201),
    (true, 1, 199, 47, [10, 10], 20, [5, 5, 5], 10),
    (true, 30, 2154, 842, [47, 47], 94, [25, 23, 29], 47),
];

const MAGIC: &[Row] = &[
    (false, 1, 199, 47, [33, 27], 76, [22, 16, 23], 45),
    (false, 30, 2154, 842, [178, 200], 76, [104, 102, 115], 201),
    (true, 1, 199, 47, [10, 10], 0, [5, 5, 5], 10),
    (true, 30, 2154, 842, [59, 59], 0, [25, 23, 29], 47),
];

fn check(kind: AttackKind, rows: &[Row]) {
    let race = race();
    let monster = monster(kind);
    for &(partner, level, hp, mp, damage, hit_rate, defence, dodge) in rows {
        let crit = if partner { [0, 0] } else { [7, 80] };
        assert_eq!(
            companion_base(&monster, &race, partner, level),
            CompanionBase {
                hp,
                mp,
                damage,
                hit_rate,
                crit,
                defence,
                dodge,
            },
            "{kind:?} {} at level {level}",
            if partner { "partner" } else { "pet" },
        );
    }
}

#[test]
fn a_melee_pet_and_partner_match_the_reference_at_each_level() {
    check(AttackKind::Melee, MELEE);
}

#[test]
fn a_ranged_pet_and_partner_match_the_reference() {
    check(AttackKind::Ranged, RANGED);
}

#[test]
fn a_magic_pet_aims_with_70_and_a_magic_partner_with_nothing() {
    check(AttackKind::Magic, MAGIC);
}

#[test]
fn the_fixed_race_replaces_both_curves_and_keeps_the_added_values() {
    let mut race = race();
    race.hp.fixed = Some(7);
    race.mp.fixed = Some(4);
    let base = companion_base(&monster(AttackKind::Melee), &race, false, 40);
    // 7 + 30 and 4 − 10; the rest follows the row as for any race.
    assert_eq!((base.hp, base.mp), (37, -6));
    assert_eq!(
        (base.damage, base.hit_rate, base.defence, base.dodge),
        ([236, 266], 241, [132, 131, 147], 255)
    );
}

#[test]
fn without_growth_the_curves_take_the_level_itself_and_mp_adds_no_z() {
    let mut race = race();
    race.hp.a = 0;
    race.mp.a = 0;
    let mut monster = monster(AttackKind::Melee);
    monster.growth = Growth::default();
    for (level, hp, mp) in [(1, 199, 39), (10, 415, 125), (50, 2355, 995)] {
        let base = companion_base(&monster, &race, false, level);
        assert_eq!((base.hp, base.mp), (hp, mp), "level {level}");
    }
}

#[test]
fn a_race_without_a_row_has_every_constant_zero() {
    let base = companion_base(&monster(AttackKind::Melee), &RaceStats::default(), false, 1);
    // HP: 0.5 + 15.5 + 0 + 30 at level 1; damage ⌊1 − 7.2 + 3.2 × −1 + 5 + 2⌋ and ⌊1 + 4.8 × −1 − 3 − 2⌋ (weapon level
    // 1 + 20 − 22, c = ⌊3 / 3⌋ + 1).
    assert_eq!(base.hp, 46);
    assert_eq!(base.damage, [-3, -9]);
}

/// The levels at which the reference server's decimal step is one below the exact `⌊(level − 1) × k / 10⌋`, for every
/// `k` from −4 to 20: `(k, first level, every so many levels)`. Every other `(k, level)` is exact.
const DECIMAL_EDGES: &[(i32, u8, u8)] = &[(-3, 11, 10), (6, 6, 5), (7, 11, 10), (15, 3, 2), (18, 6, 5)];

#[test]
fn the_curve_growth_follows_the_reference_decimal_for_every_factor_and_level() {
    for k in -4..=20 {
        for level in 1..=110u8 {
            let exact = (i32::from(level) - 1) * k;
            let exact = exact.div_euclid(10);
            let off = DECIMAL_EDGES
                .iter()
                .any(|&(edge, first, step)| edge == k && level >= first && (level - first) % step == 0);
            let expected = if k == 0 { 0 } else { exact - i32::from(off) };
            assert_eq!(curve_growth(level, k), expected, "k = {k}, level {level}");
        }
    }
}

#[test]
fn a_companion_attacks_with_its_monster_kind_and_magic_aims_with_concentration() {
    let kinds = companion_kinds(Some(AttackKind::Magic));
    assert_eq!((kinds.main, kinds.main_code), (AttackKind::Magic, 2));
    assert_eq!(kinds.main_hit, rules::stats::HitKind::Concentration);
    assert_eq!(companion_kinds(None).main, AttackKind::Melee);
    assert_eq!(companion_kinds(Some(AttackKind::Ranged)).main_code, 1);
}
