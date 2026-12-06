//! [`MonsterSheet`]: a monster's numbers, built once per kind and content version and shared by every monster of the
//! kind (D88, `docs/spec/monsters/entities.md` §4). A monster with running buffs gets an overlay of their
//! contributions (task 5.7); the damage pipeline reads `base + overlay` (task 5.4).
//!
//! The numbers come from the definition (`monster.dat`): its level, race, attack and armour levels and what the client
//! adds to each. The formulas are the reference server's for monsters in the wild ("battle entity algorithm": basic HP
//! and MP, attack, hit rate, defence, dodge), whose per-class modifier is always 0 for a wild monster. They are
//! evaluated as the reference server does, in binary floating point in its order of operations, so a value that lands
//! on a whole number lands on the same one (a few constants, such as 7.2 or 0.08, are not exact in binary); `f64`
//! arithmetic is deterministic (no fused operations), so the sheet is the same on every run and machine.
//!
//! The definition's effects (`basic_effects`, `card_effects`, `mode_effects`) are already decoded in the content; the
//! pipeline and the buffs read them from the definition when they use them (`ReadAtUse`), so the sheet copies none.

use content::{AttackKind, Element, MonsterDef, Race, Resistances};

/// The race whose numbers are fixed: totems, stones, collectables.
///
/// Source: reference server, monster race type enum (`Fixed = 8`).
pub const FIXED_RACE: u8 = 8;

/// A monster kind's numbers (see the module documentation).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct MonsterSheet {
    /// Its level.
    pub level: u8,
    /// Its race and sub-race.
    pub race: Race,
    /// Its element.
    pub element: Element,
    /// Its element's rate, in percent.
    pub element_rate: u16,
    /// Its resistances, in percent.
    pub resistances: Resistances,
    /// Maximum hit points (at least 1).
    pub max_hp: u32,
    /// Maximum mana points.
    pub max_mp: u32,
    /// The kind of its basic attack; `None` when the definition names none.
    pub attack: Option<AttackKind>,
    /// Its least and most damage.
    pub damage: [i32; 2],
    /// Its hit rate.
    pub hit_rate: i32,
    /// Its critical chance, in percent.
    pub crit_chance: i32,
    /// Its critical damage, in percent.
    pub crit_damage: i32,
    /// Its defence against melee, ranged and magic attacks.
    pub defence: [i32; 3],
    /// Its dodge (melee and ranged alike).
    pub dodge: i32,
    /// Its attack upgrade.
    pub attack_upgrade: u8,
    /// Its defence upgrade.
    pub defence_upgrade: u8,
    /// Its speed.
    pub speed: u8,
    /// The range of its basic attack, in cells.
    pub range: u8,
}

impl MonsterSheet {
    /// The sheet of a definition.
    #[must_use]
    pub fn of(def: &MonsterDef) -> Self {
        let level = def.level;
        let race = def.race.race;
        let attack = def.attack;
        let weapon_info = ai_value(def, "weapon_info");
        let damage =
            |min: bool, added: i32| base_attack(min, race, attack.kind, attack.level, weapon_info, level, added);
        Self {
            level,
            race: def.race,
            element: def.element.map_or(Element::Neutral, |element| element.element),
            element_rate: def.element.map_or(0, |element| element.rate),
            resistances: def.resistances,
            max_hp: u32::try_from(base_hp(race, level, def.hp)).unwrap_or(0).max(1),
            max_mp: u32::try_from(base_mp(race, level, def.mp)).unwrap_or(0),
            attack: attack.kind,
            damage: [damage(true, attack.damage[0]), damage(false, attack.damage[1])],
            hit_rate: base_hit_rate(race, attack.kind, attack.level, level, attack.hit_rate),
            crit_chance: i32::from(attack.crit.chance) + 4,
            crit_damage: i32::from(attack.crit.damage) + 70,
            defence: [
                base_defence(
                    race,
                    AttackKind::Melee,
                    def.defence.level,
                    level,
                    def.defence.added.melee,
                ),
                base_defence(
                    race,
                    AttackKind::Ranged,
                    def.defence.level,
                    level,
                    def.defence.added.ranged,
                ),
                base_defence(
                    race,
                    AttackKind::Magic,
                    def.defence.level,
                    level,
                    def.defence.added.magic,
                ),
            ],
            dodge: base_dodge(race, def.defence.level, level, def.defence.added.dodge),
            attack_upgrade: attack.upgrade,
            defence_upgrade: def.defence.upgrade,
            speed: def.speed,
            range: attack.range,
        }
    }

    /// `value` out of `max` as the client's percent, rounded down: 0 at none or with no maximum, at least 1 while any
    /// is left, at most 100.
    ///
    /// Source: reference server, battle entity HP and MP percentages (`(int)(hp / (float)maxHp × 100)`, `1` instead of
    /// `0` while any is left), as the players' (`presence`).
    #[must_use]
    pub fn percent(value: u32, max: u32) -> u8 {
        if value == 0 || max == 0 {
            return 0;
        }
        let percent = (u64::from(value) * 100 / u64::from(max)).clamp(1, 100);
        u8::try_from(percent).unwrap_or(100)
    }
}

/// A named AI setting of a definition (0 when absent: the content leaves zeros out).
fn ai_value(def: &MonsterDef, name: &str) -> i64 {
    def.ai
        .iter()
        .find(|(key, _)| &**key == name)
        .map_or(0, |&(_, value)| value)
}

/// The floor of an `f64` as an `i32`, saturated (the content's numbers keep it far inside).
#[expect(
    clippy::cast_possible_truncation,
    reason = "the value is floored and clamped into i32 first"
)]
fn floor(value: f64) -> i32 {
    value.floor().clamp(f64::from(i32::MIN), f64::from(i32::MAX)) as i32
}

/// The curve level of a race constant `a`: `level + ⌊(level − 1) × a / 10⌋`.
///
/// The reference server divides `level − 1` by `10 / a` in decimal arithmetic; for every race constant (−2, 0, 2, 5,
/// 10) `10 / a` is exact, so this is the exact quotient.
fn curve_level(level: u8, a: i32) -> i32 {
    let level = i32::from(level);
    level + ((level - 1) * a).div_euclid(10)
}

/// Maximum HP of a wild monster: `x² / 2 + (15.5 + b) x + c` of the curve level `x` ([`curve_level`] with `a`),
/// `(a, b, c)` by race; 7 for race 8; times 1.2 from level 37, 1.5 from 52, 1.8 from 62, 2.5 from 72 and 3.5 from
/// 82; then `added` (the definition's `hp`), floored.
///
/// Source: reference server, battle entity algorithm, basic HP (the race table and the level bands; its band "81 and
/// above" comes after "72 to 81" in a first-match switch, so level 81 takes 2.5).
#[must_use]
pub fn base_hp(race: u8, level: u8, added: i32) -> i32 {
    let (a, b, c) = match race {
        0 => (0, 2, 138),
        1 => (10, 10, 610),
        2 => (5, 0, 105),
        3 => (0, 0, 205),
        4 => (2, 5, 695),
        5 => (-2, -3, 263),
        6 => (0, -7, 21),
        _ => (0, 0, 0),
    };
    let mut hp = if race == FIXED_RACE {
        7.0
    } else {
        let x = f64::from(curve_level(level, a));
        0.5 * (x * x) + (15.5 + f64::from(b)) * x + f64::from(c)
    };
    match level {
        37..=51 => hp *= 1.2,
        52..=61 => hp *= 1.5,
        62..=71 => hp *= 1.8,
        72..=81 => hp *= 2.5,
        82.. => hp *= 3.5,
        _ => {}
    }
    floor(hp + f64::from(added))
}

/// Maximum MP of a wild monster: `⌊(5.25 + g) x + d⌋ + (k + 1) × 2 × (m + 1 + 2k)` of `x = level + ⌊(level − 1) / (10
/// / a) + z⌋`, `k = ⌊(x − 6) / 4⌋`, `m` the reference server's remainder of `x − 2` by 4, `(d, a, g, z)` by race;
/// `4 + added` for race 8; then `added` (the definition's `mp`), floored.
///
/// Source: reference server, battle entity algorithm, basic MP (the race table; `z` is added inside the floor).
#[must_use]
pub fn base_mp(race: u8, level: u8, added: i32) -> i32 {
    let (d, a, g, z) = match race {
        0 => (4.75, 0, 0, 0),
        1 => (178.75, 10, 8, 0),
        2 | 3 => (50.75, if race == 2 { -2 } else { 0 }, 4, 0),
        4 => (385.75, 10, 6, 1),
        5 => (23.75, -2, 2, 1),
        6 => (705.75, 5, 14, 0),
        FIXED_RACE => return 4_i32.saturating_add(added),
        _ => (0.0, 0, 0, 0),
    };
    let level = i32::from(level);
    // `⌊(level − 1) × a / 10 + z⌋`: `z` is a whole number, so it adds after the floor.
    let x = if a == 0 {
        level
    } else {
        level + ((level - 1) * a).div_euclid(10) + z
    };
    let k = f64::from((x - 6).div_euclid(4));
    let m = if x - 2 >= 0 { (x - 2) % 4 } else { ((x - 4) % 4).abs() };
    let mp = ((5.25 + f64::from(g)) * f64::from(x) + d).floor() + (k + 1.0) * 2.0 * (f64::from(m) + 1.0 + k * 2.0);
    floor(mp + f64::from(added))
}

/// The race constants `(a, b)` of an attack kind.
///
/// Source: reference server, battle entity algorithm, attack (its tables by attack kind and race).
const fn attack_constants(kind: Option<AttackKind>, race: u8) -> (i32, i32) {
    match (kind, race) {
        (Some(AttackKind::Melee), 0) => (35, 0),
        (Some(AttackKind::Melee), 1) => (43, 10),
        (Some(AttackKind::Melee), 2) => (33, 5),
        (Some(AttackKind::Melee), 3) => (33, 0),
        (Some(AttackKind::Melee), 4) => (38, 2),
        (Some(AttackKind::Melee), 5) => (30, -2),
        (Some(AttackKind::Melee), 6) => (26, 0),
        (Some(AttackKind::Ranged), 0) => (30, 0),
        (Some(AttackKind::Ranged), 1) => (38, 10),
        (Some(AttackKind::Ranged), 2 | 3) => (33, 0),
        (Some(AttackKind::Ranged), 4) => (38, 2),
        (Some(AttackKind::Ranged), 5) => (30, -2),
        (Some(AttackKind::Ranged), 6) => (33, 0),
        (Some(AttackKind::Magic), 0) => (25, 0),
        (Some(AttackKind::Magic), 1) => (41, 10),
        (Some(AttackKind::Magic), 2) => (33, -2),
        (Some(AttackKind::Magic), 3) => (33, 0),
        (Some(AttackKind::Magic), 4) => (38, 10),
        (Some(AttackKind::Magic), 5) => (30, -2),
        (Some(AttackKind::Magic), 6) => (53, 5),
        (Some(_), FIXED_RACE) => (23, 0),
        _ => (0, 0),
    }
}

/// A wild monster's least (`min`) or most damage: `level + (a − 7.2) + 3.2 w + ⌊(level − 1) × b / 10⌋ + added + c`
/// for the least, `level + a + 4.8 w + ⌊(level − 1) × b / 10⌋ + added − c` for the most, floored; `w` the weapon level,
/// `c = ⌊(level + 2) / (info − 1)⌋ + 1` when the weapon info is above 1, else 0.
///
/// Source: reference server, battle entity algorithm, attack.
#[must_use]
pub fn base_attack(
    min: bool,
    race: u8,
    kind: Option<AttackKind>,
    weapon: u8,
    weapon_info: i64,
    level: u8,
    added: i32,
) -> i32 {
    let (a, b) = attack_constants(kind, race);
    let level = f64::from(level);
    let weapon = f64::from(weapon);
    let c = if weapon_info > 1 {
        // `⌊(level + 2) / (info − 1)⌋` in decimal arithmetic: an exact quotient.
        #[expect(
            clippy::cast_possible_truncation,
            reason = "levels are below 256 and the info a small number"
        )]
        let quotient = ((level as i64 + 2).div_euclid(weapon_info - 1)) as f64;
        quotient + 1.0
    } else {
        0.0
    };
    let growth = ((level - 1.0) * (f64::from(b) / 10.0)).floor();
    let added = f64::from(added);
    if min {
        floor(level + (f64::from(a) - 7.2) + 3.2 * weapon + growth + added + c)
    } else {
        floor(level + f64::from(a) + 4.8 * weapon + growth + added - c)
    }
}

/// A wild monster's hit rate: melee `level + 4 w + a + ⌊(level − 1) × b / 10⌋ + added`; ranged `2 level + 4 w + a +
/// 2 ⌊(level − 1) × b / 10⌋ + added`; magic `70 + added`; `(a, b)` by race.
///
/// Source: reference server, battle entity algorithm, hit rate.
#[must_use]
pub fn base_hit_rate(race: u8, kind: Option<AttackKind>, weapon: u8, level: u8, added: i32) -> i32 {
    let (a, b) = match (kind, race) {
        (Some(AttackKind::Melee), 0) => (22, 0),
        (Some(AttackKind::Melee), 1) => (30, 10),
        (Some(AttackKind::Melee), 2 | 3 | 6) => (25, 0),
        (Some(AttackKind::Melee), 4) => (30, 2),
        (Some(AttackKind::Melee), 5) => (22, -2),
        (Some(AttackKind::Ranged), 0) => (28, 0),
        (Some(AttackKind::Ranged), 1) => (44, 10),
        (Some(AttackKind::Ranged), 2 | 3 | 6) => (34, 0),
        (Some(AttackKind::Ranged), 4) => (44, 2),
        (Some(AttackKind::Ranged), 5) => (28, -2),
        (Some(AttackKind::Melee | AttackKind::Ranged), FIXED_RACE) => (15, 0),
        _ => (0, 0),
    };
    let (level, weapon, added) = (f64::from(level), f64::from(weapon), f64::from(added));
    let growth = ((level - 1.0) * (f64::from(b) / 10.0)).floor();
    match kind {
        Some(AttackKind::Melee) => floor(level + 4.0 * weapon + f64::from(a) + growth + added),
        Some(AttackKind::Ranged) => floor(2.0 * level + 4.0 * weapon + f64::from(a) + growth * 2.0 + added),
        Some(AttackKind::Magic) => 70_i32.saturating_add(floor(added)),
        None => 0,
    }
}

/// A wild monster's dodge: `level + 4 w + a + ⌊(level − 1) × b / 10⌋ + added`, `w` the armour level, `(a, b)` by
/// race.
///
/// Source: reference server, battle entity algorithm, dodge.
#[must_use]
pub fn base_dodge(race: u8, armour: u8, level: u8, added: i32) -> i32 {
    let (a, b) = match race {
        0 => (26, 0),
        1 => (34, 10),
        2 | 3 | 6 => (29, 0),
        4 => (34, 2),
        5 => (26, -2),
        FIXED_RACE => (19, 0),
        _ => (0, 0),
    };
    let (level, armour) = (f64::from(level), f64::from(armour));
    let growth = ((level - 1.0) * (f64::from(b) / 10.0)).floor();
    floor(level + 4.0 * armour + f64::from(a) + growth + f64::from(added))
}

/// A wild monster's defence against an attack kind: `2 w + r + ⌊(w + 5) × f⌋ + (level − 1) × g / 100 + added`,
/// floored, `w` the armour level, `f` 0.08 melee, 0.36 ranged, 0.04 magic, `(r, g)` by race and kind.
///
/// Source: reference server, battle entity algorithm, defence (its race tables).
#[must_use]
pub fn base_defence(race: u8, kind: AttackKind, armour: u8, level: u8, added: i32) -> i32 {
    let table: [f64; 6] = match race {
        0 => [16.0, 13.5, 11.0, 50.0, 50.0, 50.0],
        1 => [20.0, 17.0, 19.0, 100.0, 100.0, 100.0],
        2 => [15.0, 15.0, 15.0, 75.0, 50.0, 40.0],
        3 => [15.0, 15.0, 15.0, 50.0, 50.0, 50.0],
        4 => [17.4, 17.4, 17.4, 60.0, 60.0, 100.0],
        5 => [13.4, 13.4, 13.4, 40.0, 40.0, 40.0],
        6 => [11.5, 15.0, 25.0, 50.0, 50.0, 75.0],
        FIXED_RACE => [10.0, 10.0, 10.0, 100.0, 100.0, 100.0],
        _ => [0.0; 6],
    };
    let (column, factor) = match kind {
        AttackKind::Melee => (0, 0.08),
        AttackKind::Ranged => (1, 0.36),
        AttackKind::Magic => (2, 0.04),
    };
    let base = table.get(column).copied().unwrap_or(0.0);
    let growth = table.get(column + 3).copied().unwrap_or(0.0);
    let (level, armour) = (f64::from(level), f64::from(armour));
    floor(2.0 * armour + base + ((armour + 5.0) * factor).floor() + (level - 1.0) * (growth / 100.0) + f64::from(added))
}
