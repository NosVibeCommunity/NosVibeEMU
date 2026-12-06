//! Stages 14 to 17: PvP, the low-damage rule, a monster's level bonus, setters and caps (`damage.md` §2.15–§2.18).

use content::{LowDamage, PctMaxHp};

use super::share;

/// The share of a PvP hit a player takes: `⌊T × pct⌋` (every source that covers PvP: half).
#[must_use]
pub fn pvp(total: i32, damage_pct: u8) -> i32 {
    share(total, i32::from(damage_pct))
}

/// Whether the low-damage rule replaces the damage: at or below its threshold.
#[must_use]
pub const fn is_low(total: i32, rule: &LowDamage) -> bool {
    total <= rule.threshold
}

/// "Deals a percent of the target's maximum HP": the damage replaced, or the share added.
#[must_use]
pub fn pct_max_hp(total: i32, hp_max: i32, pct: i32, how: PctMaxHp) -> i32 {
    let part = share(hp_max.max(0), pct);
    match how {
        PctMaxHp::Replace => part,
        PctMaxHp::Add => total.saturating_add(part),
    }
}

/// At most `cap`, when one is set (a positive cap).
#[must_use]
pub fn capped(total: i32, cap: Option<i32>) -> i32 {
    match cap {
        Some(cap) if cap > 0 => total.min(cap),
        _ => total,
    }
}
