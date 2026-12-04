//! Stated caps (rule R5): bounds the client's own texts give a summed value, applied when the total is read, never
//! to a single contribution.
//!
//! Source: the owner's BCard catalogue §2.1, R5 (the client texts: "max. 80 %", "max. 75 %"). The other R5 caps bound
//! a value per hit or per use (of max HP, of a pool), not a sheet total: Phase 5 applies them where it uses them.

use effects::{Bucket, StatId};

/// The bounds `(lowest, highest)` of a stat's total, if the client states any.
///
/// Cooldown reduction (17.4 `x2`, 81.3 `x2`, decoded as negative `cooldown.pct` and `cooldown.magic_pct`) is at most
/// 80 %.
#[must_use]
pub const fn stat_bounds(stat: StatId) -> Option<(i32, i32)> {
    match stat {
        StatId::CooldownPct | StatId::CooldownMagicPct => Some((-80, i32::MAX)),
        _ => None,
    }
}

/// The bounds `(lowest, highest)` of a damage bucket's sum, if the client states any.
///
/// Damage received in PvP (71.4 `x1`, 128.1 `x2`, decoded as negative `dmg.total.pvp_taken`) is reduced by at most
/// 75 %. Both are conditional (PvP, Glacernon), so the damage pipeline applies the bound to what it sums for a hit.
#[must_use]
pub const fn bucket_bounds(bucket: Bucket) -> Option<(i32, i32)> {
    match bucket {
        Bucket::TotalPvpTaken => Some((-75, i32::MAX)),
        _ => None,
    }
}
