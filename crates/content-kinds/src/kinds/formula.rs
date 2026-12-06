//! The `formula` kind: the damage pipeline's constants and switches (`formula.toml`; plan §8.3, phase 5 D91, D92).
//!
//! One document, every field optional: a missing field, or a content without the file, takes the default, which is
//! the owner's decision where one exists and else the damage research's most likely option (`docs/spec/combat/
//! damage.md` lists each with its source). The structure of the pipeline is code (`rules::combat`); its numbers and
//! the placements the sources still disagree on are here, so task 5.5's evidence changes a line, not the code.

use crate::problem::{Location, Problem, Reason};
use serde::{Deserialize, Serialize};

/// `formula.toml` as written.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(default, deny_unknown_fields)]
pub struct FormulaDoc {
    /// The base attack.
    pub base: BaseConstants,
    /// The upgrade lead's bonus.
    pub upgrade: UpgradeConstants,
    /// A monster's hidden defence by its level (player → monster), lowest band first.
    pub hidden_defence: Vec<FactorBand>,
    /// A monster's damage bonus on players by its level (monster → player), lowest band first.
    pub monster_bonus: Vec<FactorBand>,
    /// The element advantage matrix.
    pub element: ElementConstants,
    /// The hit chance.
    pub hit: HitConstants,
    /// The crit chance.
    pub crit: CritConstants,
    /// The penalty of ranged attacks at close range.
    pub range_penalty: RangePenalty,
    /// The low-damage rule.
    pub low_damage: LowDamage,
    /// Player against player.
    pub pvp: PvpConstants,
    /// The placements the sources disagree on.
    pub switches: Switches,
}

/// The base attack's constants.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct BaseConstants {
    /// Added to every base attack (the "+15"). Source: every source (research §4.1 step 5).
    pub bonus: i32,
}

impl Default for BaseConstants {
    fn default() -> Self {
        Self { bonus: 15 }
    }
}

/// The upgrade lead's bonus.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct UpgradeConstants {
    /// The bonus in percent of a lead of 0 to 13 (a larger lead takes the last). Source: research §4.1 step 2 (+1 to
    /// +10 every source; +11 to +13 the official Act 10 patch notes); the calculator agrees from +1 to +13 but for +11,
    /// where it answers 220 %: the patch notes win (official), an in-game check settles it (`damage.md` §8).
    pub pct: [u16; UPGRADE_LEADS],
}

/// The upgrade leads the table has: 0 to 13.
pub const UPGRADE_LEADS: usize = 14;

impl Default for UpgradeConstants {
    fn default() -> Self {
        Self {
            pct: [0, 10, 15, 22, 32, 43, 54, 65, 90, 120, 200, 220, 245, 300],
        }
    }
}

/// A band of monster levels and its factor: from `from` up to the next band, the value is the level × `factor`.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct FactorBand {
    /// The least level of the band.
    pub from: u8,
    /// The factor.
    pub factor: u8,
}

/// The default bands of the hidden defence and of the monster bonus: ×0 below 45, ×1 from 45, ×2 from 56, ×5 from
/// 65. Source: research §4.1 step 8 (values: both reference servers, the guides, V1's 57 → 114; the 55 and 65 edges
/// disputed: Q-new-10).
pub const DEFAULT_LEVEL_BANDS: [FactorBand; 3] = [
    FactorBand { from: 45, factor: 1 },
    FactorBand { from: 56, factor: 2 },
    FactorBand { from: 65, factor: 5 },
];

/// The elements in the matrix's order: neutral, fire, water, light, shadow.
pub const ELEMENTS: usize = 5;

/// The element advantage, percent, by the attacker's element (rows) and the defender's (columns), each in the order
/// neutral, fire, water, light, shadow.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct ElementConstants {
    /// The matrix.
    pub matrix: [[u16; ELEMENTS]; ELEMENTS],
}

impl Default for ElementConstants {
    /// Every source agrees (research §2.5 table row 25): against neutral 130 %; fire ↔ water 200 %; light ↔ shadow
    /// 300 %; fire → shadow, water → light, light → fire, shadow → water 150 %; otherwise 100 %.
    fn default() -> Self {
        Self {
            matrix: [
                [100, 100, 100, 100, 100],
                [130, 100, 200, 100, 150],
                [130, 200, 100, 150, 100],
                [130, 150, 100, 100, 300],
                [130, 100, 150, 300, 100],
            ],
        }
    }
}

/// The hit chance of melee and ranged attacks: `100 / π × atan(slope × gap + offset) + 50` percent, where `gap` is
/// (hit rate + morale × weight) − (dodge + morale × weight), at least `min_pct`. Source: the reference server's
/// curve (research §2.1; the formula is open, Q-new-1).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct HitConstants {
    /// The slope, in thousandths.
    pub slope_per_mille: u16,
    /// The offset inside the arc tangent, in thousandths.
    pub offset_per_mille: i32,
    /// What one point of morale is worth in hit rate and dodge.
    pub morale_weight: u16,
    /// The least chance, percent.
    pub min_pct: u8,
}

impl Default for HitConstants {
    fn default() -> Self {
        Self {
            slope_per_mille: 15,
            offset_per_mille: 2000,
            morale_weight: 4,
            min_pct: 40,
        }
    }
}

/// The crit chance.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct CritConstants {
    /// The most crit chance, percent.
    pub max_chance: u8,
}

impl Default for CritConstants {
    fn default() -> Self {
        Self { max_chance: 100 }
    }
}

/// Ranged attacks at close range deal less. Source: the calculator's answers (`evidence/combat/range/
/// calculator.toml`: ×0.7 at 1 cell, none from 2); research §4.1 step 10 (the reference server and the 2011 guide:
/// at 2 cells or less; V1 "under 3 cells"; the 2024 guide ×0.75).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct RangePenalty {
    /// The farthest distance in cells that is penalised.
    pub max_distance: u8,
    /// The change in percent (negative: less damage).
    pub pct: i16,
}

impl Default for RangePenalty {
    fn default() -> Self {
        Self {
            max_distance: 1,
            pct: -30,
        }
    }
}

/// A hit at or below `threshold` deals a random `min..=max` instead. Source: both reference servers and the 2011
/// guide (research §4.1 step 14).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct LowDamage {
    /// The threshold.
    pub threshold: i32,
    /// The least random damage.
    pub min: i32,
    /// The most.
    pub max: i32,
}

impl Default for LowDamage {
    fn default() -> Self {
        Self {
            threshold: 5,
            min: 1,
            max: 5,
        }
    }
}

/// Player against player. Source: research §4.3 (every source that covers PvP halves; the client states the 75 %
/// cap).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct PvpConstants {
    /// The share of the damage a player takes from a player, percent.
    pub damage_pct: u8,
    /// The most "damage received in PvP" can be reduced, percent.
    pub taken_cap: u8,
}

impl Default for PvpConstants {
    fn default() -> Self {
        Self {
            damage_pct: 50,
            taken_cap: 75,
        }
    }
}

/// Where the +15 goes relative to S-%.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Plus15 {
    /// `⌈B0 × (1 + S)⌉ + 15` (V1 13:00).
    #[default]
    AfterSPct,
    /// `(B0 + 15) × (1 + S)` (the 2024 guide).
    InsideSPct,
}

/// How a multiplier rounds.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum RoundingChoice {
    /// Down.
    #[default]
    Floor,
    /// Up.
    Ceil,
}

/// Whether two percentages are one multiplier or two.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Combine {
    /// Each its own floored multiplier.
    #[default]
    Separate,
    /// Added into one.
    Summed,
}

/// When the crit takes the middle of the weapon's range.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum CritMidpoint {
    /// After the upgrade lead (V1, the 2024 guide).
    #[default]
    AfterUpgrade,
    /// Before it (the reference server).
    BeforeUpgrade,
}

/// How a target's "chance of receiving a crit" joins the attacker's crit chance.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum CritReceivedChance {
    /// Added (both reference servers).
    #[default]
    Add,
    /// Multiplies (V1 8:43).
    Multiply,
}

/// How a target's "crit damage received" joins the attacker's crit damage.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum CritReceivedDamage {
    /// Added to the crit damage (a reduction subtracts: V1, the guides, the reference server).
    #[default]
    Add,
    /// Multiplies the crit damage.
    Multiply,
}

/// Where a monster's hidden defence is subtracted.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum HiddenDefencePlace {
    /// Right after the crit, from the physical damage (owner, 2026-12-04; V1).
    #[default]
    AfterCrit,
    /// From the total at the end (the 2011 guide, the reference server).
    AtEnd,
}

/// What a skill of another element than the fairy's keeps.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Mismatch {
    /// The fairy damage is 0, the flat energies stay (the reference server, the 2024 guide).
    EnergiesOnly,
    /// No element damage at all (the calculator's answers: `evidence/combat/element/calculator.toml`).
    #[default]
    Nothing,
    /// Everything stays.
    Everything,
}

/// What "element damage taken" scales.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ElementTaken {
    /// The element part only.
    #[default]
    Element,
    /// The whole hit (the reference server).
    Total,
}

/// What a "deals a percent of the target's maximum HP" effect does.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum PctMaxHp {
    /// It replaces the damage (the reference server).
    #[default]
    Replace,
    /// It adds to the damage.
    Add,
}

/// What `su` shows of a PvP hit.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum PvpDisplay {
    /// The halved damage, which the HP loses (the reference server).
    #[default]
    Halved,
    /// The whole damage; the HP loses the halved (a 2019 guide).
    Full,
}

/// The placements the sources disagree on (research §4.4 and §5), each one switch; the defaults are the owner's
/// decisions or the calculator's answers (`docs/spec/combat/damage.md` §8), else the research's most likely option.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(default, deny_unknown_fields)]
pub struct Switches {
    /// The +15 after S-% or inside it.
    pub plus15: Plus15,
    /// How S-% rounds (V1: up).
    pub s_pct_rounding: RoundingChoice,
    /// How a decrease rounds (the calculator's range penalty: up, `evidence/combat/range/calculator.toml`; the 2024
    /// guide: up; the guides of 2011 and the reference server: down).
    pub decrease_rounding: RoundingChoice,
    /// Attack % (103.x) and soft damage: two multipliers or one.
    pub attack_pct_and_soft: Combine,
    /// When the crit takes the weapon's middle.
    pub crit_midpoint: CritMidpoint,
    /// A target's "chance of receiving a crit".
    pub crit_received_chance: CritReceivedChance,
    /// A target's "crit damage received".
    pub crit_received_damage: CritReceivedDamage,
    /// Where the hidden defence goes.
    pub hidden_defence: HiddenDefencePlace,
    /// Whether the type B factors (range, boss and iron-skin reductions) also cut morale (owner, 2026-12-04: yes).
    pub morale_in_type_b: bool,
    /// What a skill of another element than the fairy's keeps.
    pub element_mismatch: Mismatch,
    /// What "element damage taken" scales.
    pub element_taken: ElementTaken,
    /// What a "percent of the target's maximum HP" effect does.
    pub pct_max_hp: PctMaxHp,
    /// What `su` shows of a PvP hit.
    pub pvp_display: PvpDisplay,
    /// Whether a monster's base attack gets the +15 too (the reference server: yes).
    pub monster_plus15: bool,
    /// Whether a monster hit by a companion has its hidden defence, as when a player hits it (D120: `Assumed`, the
    /// reference server runs one formula for every attacker).
    pub mate_hidden_defence: bool,
}

impl Default for Switches {
    fn default() -> Self {
        Self {
            plus15: Plus15::AfterSPct,
            s_pct_rounding: RoundingChoice::Ceil,
            decrease_rounding: RoundingChoice::Ceil,
            attack_pct_and_soft: Combine::Separate,
            crit_midpoint: CritMidpoint::AfterUpgrade,
            crit_received_chance: CritReceivedChance::Add,
            crit_received_damage: CritReceivedDamage::Add,
            hidden_defence: HiddenDefencePlace::AfterCrit,
            morale_in_type_b: true,
            element_mismatch: Mismatch::Nothing,
            element_taken: ElementTaken::Element,
            pct_max_hp: PctMaxHp::Replace,
            pvp_display: PvpDisplay::Halved,
            monster_plus15: true,
            mate_hidden_defence: true,
        }
    }
}

/// The checked constants ([`crate::reload::ContentPart::Formula`]); [`Formula::default`] when the content has no
/// `formula.toml`.
#[derive(Clone, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct Formula {
    /// The base attack.
    pub base: BaseConstants,
    /// The upgrade lead's bonus.
    pub upgrade: UpgradeConstants,
    /// The hidden defence bands, lowest first.
    pub hidden_defence: Box<[FactorBand]>,
    /// The monster bonus bands, lowest first.
    pub monster_bonus: Box<[FactorBand]>,
    /// The element matrix.
    pub element: ElementConstants,
    /// The hit chance.
    pub hit: HitConstants,
    /// The crit chance.
    pub crit: CritConstants,
    /// The range penalty.
    pub range_penalty: RangePenalty,
    /// The low-damage rule.
    pub low_damage: LowDamage,
    /// Player against player.
    pub pvp: PvpConstants,
    /// The switches.
    pub switches: Switches,
}

impl Default for Formula {
    fn default() -> Self {
        Self {
            base: BaseConstants::default(),
            upgrade: UpgradeConstants::default(),
            hidden_defence: DEFAULT_LEVEL_BANDS.into(),
            monster_bonus: DEFAULT_LEVEL_BANDS.into(),
            element: ElementConstants::default(),
            hit: HitConstants::default(),
            crit: CritConstants::default(),
            range_penalty: RangePenalty::default(),
            low_damage: LowDamage::default(),
            pvp: PvpConstants::default(),
            switches: Switches::default(),
        }
    }
}

impl Default for FormulaDoc {
    fn default() -> Self {
        Formula::default().to_doc()
    }
}

/// The largest percentage a table may hold (an upgrade bonus, an element advantage).
pub const MAX_PCT: u16 = 1000;

impl Formula {
    /// The document that writes it.
    #[must_use]
    pub fn to_doc(&self) -> FormulaDoc {
        FormulaDoc {
            base: self.base,
            upgrade: self.upgrade,
            hidden_defence: self.hidden_defence.to_vec(),
            monster_bonus: self.monster_bonus.to_vec(),
            element: self.element,
            hit: self.hit,
            crit: self.crit,
            range_penalty: self.range_penalty,
            low_damage: self.low_damage,
            pvp: self.pvp,
            switches: self.switches,
        }
    }

    /// The document as `formula.toml` text (every field written).
    #[must_use]
    pub fn to_text(&self) -> String {
        toml::to_string(&self.to_doc()).unwrap_or_default()
    }

    /// The bonus in percent of an upgrade lead: 0 for none or a negative lead, the last value beyond the table.
    #[must_use]
    pub fn upgrade_pct(&self, lead: i32) -> u16 {
        let table = &self.upgrade.pct;
        let last = table.len().saturating_sub(1);
        let index = usize::try_from(lead.max(0)).unwrap_or(0).min(last);
        table.get(index).copied().unwrap_or(0)
    }

    /// A band table's value at a level: the level × the factor of the highest band that starts at or below it.
    #[must_use]
    pub fn band_value(bands: &[FactorBand], level: u8) -> i32 {
        let factor = bands
            .iter()
            .rev()
            .find(|band| band.from <= level)
            .map_or(0, |band| band.factor);
        i32::from(level) * i32::from(factor)
    }

    /// The element advantage in percent of an attacker's element (by its matrix index) on a defender's.
    #[must_use]
    pub fn advantage_pct(&self, attacker: usize, defender: usize) -> u16 {
        self.element
            .matrix
            .get(attacker)
            .and_then(|row| row.get(defender))
            .copied()
            .unwrap_or(100)
    }

    /// The document checked: tables ordered and bounded, ranges not inverted.
    pub fn check(doc: &FormulaDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let mut range = |field: &'static str, value: i64, least: i64, most: i64| {
            if !(least..=most).contains(&value) {
                problems.push(Problem::new(
                    location.field(field),
                    Reason::OutOfRange { value, least, most },
                ));
            }
        };
        let mut previous = 0;
        for &pct in &doc.upgrade.pct {
            // Never below the lead before: a higher lead never gives less.
            range("upgrade.pct", i64::from(pct), i64::from(previous), i64::from(MAX_PCT));
            previous = pct.max(previous);
        }
        for ([from, factor], bands) in [
            (["hidden_defence.from", "hidden_defence.factor"], &doc.hidden_defence),
            (["monster_bonus.from", "monster_bonus.factor"], &doc.monster_bonus),
        ] {
            let mut least = 0;
            for band in bands {
                // Strictly rising: each band starts above the one before.
                range(from, i64::from(band.from), least, i64::from(u8::MAX));
                least = i64::from(band.from) + 1;
                range(factor, i64::from(band.factor), 0, 100);
            }
        }
        for values in &doc.element.matrix {
            for &pct in values {
                range("element.matrix", i64::from(pct), 0, i64::from(MAX_PCT));
            }
        }
        range("base.bonus", i64::from(doc.base.bonus), -1000, 1000);
        range("hit.slope_per_mille", i64::from(doc.hit.slope_per_mille), 1, 1000);
        range(
            "hit.offset_per_mille",
            i64::from(doc.hit.offset_per_mille),
            -100_000,
            100_000,
        );
        range("hit.morale_weight", i64::from(doc.hit.morale_weight), 0, 100);
        range("hit.min_pct", i64::from(doc.hit.min_pct), 0, 100);
        range("crit.max_chance", i64::from(doc.crit.max_chance), 0, 100);
        range("range_penalty.pct", i64::from(doc.range_penalty.pct), -100, 100);
        range("low_damage.threshold", i64::from(doc.low_damage.threshold), 0, 10_000);
        range("low_damage.min", i64::from(doc.low_damage.min), 0, 10_000);
        range("low_damage.max", i64::from(doc.low_damage.max), 0, 10_000);
        range("pvp.damage_pct", i64::from(doc.pvp.damage_pct), 0, 100);
        range("pvp.taken_cap", i64::from(doc.pvp.taken_cap), 0, 100);
        if doc.low_damage.min > doc.low_damage.max {
            problems.push(Problem::new(
                location.field("low_damage"),
                Reason::Inverted {
                    min: i64::from(doc.low_damage.min),
                    max: i64::from(doc.low_damage.max),
                },
            ));
        }
        (problems.len() == before).then(|| Self {
            base: doc.base,
            upgrade: doc.upgrade,
            hidden_defence: doc.hidden_defence.clone().into(),
            monster_bonus: doc.monster_bonus.clone().into(),
            element: doc.element,
            hit: doc.hit,
            crit: doc.crit,
            range_penalty: doc.range_penalty,
            low_damage: doc.low_damage,
            pvp: doc.pvp,
            switches: doc.switches,
        })
    }

    /// The bytes it holds on the heap: its band tables.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        size_of_val(&*self.hidden_defence) + size_of_val(&*self.monster_bonus)
    }
}
