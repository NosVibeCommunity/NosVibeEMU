//! The class and level base (decision D63): the formula here, its per-class constants in `classes.toml`
//! ([`ClassStats`]), base speed in `world.toml`.
//!
//! Source: the reference server's battle entity algorithms (base statistic, basic HP and MP for the human race) and
//! its player entity (which kind of attack, hit rate and defence each class's two weapons use); the owner chose its
//! values (2026-12-04). `docs/spec/stats/sheet.md` §2.

use content::{AttackKind, ClassStats};
use ids::Class;

/// A character's base statistics at a level, before any item.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct BaseStats {
    /// Attack by kind: melee, ranged, magic.
    pub attack: [i32; 3],
    /// Hit rate of melee and ranged attacks (magic has none: concentration).
    pub hit: [i32; 2],
    /// Defence against melee, ranged and magic attacks.
    pub defence: [i32; 3],
    /// Dodge of melee and ranged attacks.
    pub dodge: [i32; 2],
    /// Maximum HP.
    pub hp: i32,
    /// Maximum MP.
    pub mp: i32,
}

/// The base statistics of a class's constants at a level.
///
/// Each value grows as `g(rate) = level + 9 + ⌊(level − 1) × rate / 10⌋`, `rate` the class's growth in tenths per
/// level: attack of a kind `g(kind)`; hit rate and dodge `g(ranged)` (the reference server grows both with the ranged
/// rate, melee hit rate and melee dodge too), ranged hit rate twice that; defence of a kind `⌊g(kind) / 2⌋`. The
/// class's own values ([`ClassStats::attack`], ...) are added to each. HP and MP: [`base_hp`], [`base_mp`].
#[must_use]
pub fn base(level: u8, constants: &ClassStats) -> BaseStats {
    // Widened, then saturated into the sheet's numbers: content validation bounds the constants, and the formula
    // never overflows whatever they are (council P4B, Y9).
    let grow = |rate: i32| i64::from(level) + 9 + (i64::from(level) - 1).saturating_mul(i64::from(rate)).div_euclid(10);
    let add = |value: i64, constant: i32| saturate(value.saturating_add(i64::from(constant)));
    let growth = constants.growth;
    let (melee, ranged, magic) = (grow(growth.melee), grow(growth.ranged), grow(growth.magic));
    BaseStats {
        attack: [
            add(melee, constants.attack.melee),
            add(ranged, constants.attack.ranged),
            add(magic, constants.attack.magic),
        ],
        hit: [
            add(ranged, constants.hit_rate.melee),
            add(ranged.saturating_mul(2), constants.hit_rate.ranged),
        ],
        defence: [
            add(melee.div_euclid(2), constants.defence.melee),
            add(ranged.div_euclid(2), constants.defence.ranged),
            add(magic.div_euclid(2), constants.defence.magic),
        ],
        dodge: [add(ranged, constants.dodge.melee), add(ranged, constants.dodge.ranged)],
        hp: base_hp(level, constants.hp),
        mp: base_mp(level, constants.mp),
    }
}

/// A wide number in the sheet's range.
fn saturate(value: i64) -> i32 {
    i32::try_from(value).unwrap_or(if value < 0 { i32::MIN } else { i32::MAX })
}

/// The level the HP and MP curves read: `level + ⌊(level − 1) × modifier / 10⌋`.
///
/// The reference server divides by `10 / modifier` in decimal arithmetic; for every modifier the content uses (0, 1,
/// 2, 3, 5, 8) that is this exact quotient.
fn curve_level(level: u8, modifier: i32) -> i128 {
    let level = i128::from(level);
    level + ((level - 1) * i128::from(modifier)).div_euclid(10)
}

/// Maximum HP at a level with the class's HP modifier: `⌊x² / 2 + 15.5 x + 205⌋` of the curve level `x` (the human
/// race's curve), saturated into the sheet's numbers.
#[must_use]
pub fn base_hp(level: u8, modifier: i32) -> i32 {
    let x = curve_level(level, modifier);
    let hp = (x * x + 31 * x + 410).div_euclid(2);
    i32::try_from(hp).unwrap_or(if hp < 0 { i32::MIN } else { i32::MAX })
}

/// Maximum MP at a level with the class's MP modifier: `⌊9.25 x + 50.75⌋ + (k + 1) × 2 × (m + 1 + 2k)` of the curve
/// level `x`, with `k = ⌊(x − 6) / 4⌋` and `m` the reference server's remainder of `x − 2` by 4 (for a negative
/// number, `|(x − 4) rem 4|`) (the human race's curve), saturated into the sheet's numbers.
#[must_use]
pub fn base_mp(level: u8, modifier: i32) -> i32 {
    let x = curve_level(level, modifier);
    let k = (x - 6).div_euclid(4);
    let m = if x - 2 >= 0 { (x - 2) % 4 } else { ((x - 4) % 4).abs() };
    let mp = (37 * x + 203).div_euclid(4) + (k + 1) * 2 * (m + 1 + 2 * k);
    i32::try_from(mp).unwrap_or(if mp < 0 { i32::MIN } else { i32::MAX })
}

/// Which hit rate an attack uses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum HitKind {
    /// Melee hit rate (`hit.flat.melee`).
    Melee,
    /// Ranged hit rate (`hit.flat.ranged`).
    Ranged,
    /// The mage's main attack: concentration (`concentration.flat`), no base.
    Concentration,
}

/// A class's two attacks: which damage and hit rate each reads, and their codes in `sc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ClassKinds {
    /// The main weapon's damage kind.
    pub main: AttackKind,
    /// The main weapon's hit rate.
    pub main_hit: HitKind,
    /// The main attack's code in `sc`.
    pub main_code: u8,
    /// The secondary weapon's damage kind.
    pub secondary: AttackKind,
    /// The secondary weapon's hit rate.
    pub secondary_hit: HitKind,
    /// The secondary attack's code in `sc`.
    pub secondary_code: u8,
}

/// The two attacks of a class.
///
/// Source: the reference server's player entity (damage, hit rate, critical values by class and weapon) and its `sc`
/// generator (the codes; the martial artist has none set, so both are 0). Main: melee for adventurer, swordsman and
/// martial artist, ranged for the archer, magic for the mage (hit rate from concentration, no critical hits).
/// Secondary: melee damage and hit rate for the archer, ranged for the others. The reference server's base gives the
/// adventurer's and martial artist's secondary attack the melee hit rate; the official window shows the ranged one
/// (a level-1 adventurer: 20, not 10; owner, 2026-12-05), as its own hit-rate effects already route.
#[must_use]
pub const fn class_kinds(class: Class) -> ClassKinds {
    use AttackKind::{Magic, Melee, Ranged};
    let (main, main_hit, main_code, secondary, secondary_hit, secondary_code) = match class {
        Class::Adventurer => (Melee, HitKind::Melee, 0, Ranged, HitKind::Ranged, 1),
        Class::Swordsman => (Melee, HitKind::Melee, 0, Ranged, HitKind::Ranged, 1),
        Class::Archer => (Ranged, HitKind::Ranged, 1, Melee, HitKind::Melee, 0),
        Class::Mage => (Magic, HitKind::Concentration, 2, Ranged, HitKind::Ranged, 1),
        Class::MartialArtist => (Melee, HitKind::Melee, 0, Ranged, HitKind::Ranged, 0),
    };
    ClassKinds {
        main,
        main_hit,
        main_code,
        secondary,
        secondary_hit,
        secondary_code,
    }
}
