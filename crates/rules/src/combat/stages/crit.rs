//! Stage 1 (the crit roll's chance) and the crit multiplier on the physical damage (`damage.md` §2.2, §2.9).

use content::{CritReceivedChance, CritReceivedDamage, RoundingChoice};

use super::{saturate, scale};
use crate::combat::rolls::Chance;

/// The crit chance in percent of an attacker's `chance` against a target's "chance of receiving a crit"
/// (`received`), within 0 and `max`. Added by default (both reference servers); V1 multiplies (research Q-new-2).
#[must_use]
pub fn crit_chance(chance: i32, received: i32, how: CritReceivedChance, max: u8) -> Chance {
    let pct = match how {
        CritReceivedChance::Add => i64::from(chance) + i64::from(received),
        CritReceivedChance::Multiply => (i64::from(chance) * (100 + i64::from(received))).div_euclid(100),
    };
    Chance::pct(saturate(pct.clamp(0, i64::from(max))))
}

/// The crit damage bonus in percent of an attacker's `damage` against a target's "crit damage received"
/// (`received`, negative for a reduction), at least 0. Added by default: a reduction subtracts (V1 8:19, the guides,
/// the reference server); the other choice multiplies.
#[must_use]
pub fn crit_bonus(damage: i32, received: i32, how: CritReceivedDamage) -> i32 {
    let pct = match how {
        CritReceivedDamage::Add => i64::from(damage) + i64::from(received),
        CritReceivedDamage::Multiply => (i64::from(damage) * (100 + i64::from(received))).div_euclid(100),
    };
    saturate(pct.max(0))
}

/// The physical damage of a crit: `⌊N × (1 + bonus)⌋` (research §4.1 step 7).
#[must_use]
pub fn crit_damage(physical: i32, bonus: i32) -> i32 {
    scale(physical, bonus.max(0), RoundingChoice::Floor)
}
