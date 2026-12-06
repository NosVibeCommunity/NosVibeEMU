//! Stages 2 to 4: the upgrade lead, the crit midpoint, the damage roll's range (`damage.md` §2.3, §2.4).

use content::RoundingChoice;

use super::{saturate, scale, share};
use crate::combat::context::Range;

/// The upgrade lead: the attack's level (weapon upgrade and `attack.level`) less the defence's (armour upgrade and
/// `defence.level`). Positive: the weapon gains; negative: the armour gains.
#[must_use]
pub const fn lead(attack_level: i32, defence_level: i32) -> i32 {
    attack_level.saturating_sub(defence_level)
}

/// A weapon's range raised by the lead's bonus: each end `⌊end × (1 + T)⌋` (research §4.1 step 2; V1's 398–443 at
/// +7 → 656–730).
#[must_use]
pub fn raise(range: Range, pct: i32) -> Range {
    Range {
        min: scale(range.min, pct, RoundingChoice::Floor),
        max: scale(range.max, pct, RoundingChoice::Floor),
    }
}

/// What the armour gains from a negative lead: `⌊armour × T⌋`, the armour's own defence only (research §4.1 step 2:
/// the reference server and the guides).
#[must_use]
pub fn armour_bonus(armour: i32, pct: i32) -> i32 {
    share(armour.max(0), pct)
}

/// A crit's range: its least becomes `⌊(least + most) / 2⌋` (research §4.1 step 3).
#[must_use]
pub fn midpoint(range: Range) -> Range {
    let middle = (i64::from(range.min) + i64::from(range.max)).div_euclid(2);
    Range {
        min: saturate(middle).max(range.min),
        max: range.max,
    }
}

/// The range rolled: the character's own part and the weapon's added end to end.
#[must_use]
pub const fn rolled(own: Range, weapon: Range) -> Range {
    Range {
        min: own.min.saturating_add(weapon.min),
        max: own.max.saturating_add(weapon.max),
    }
}
