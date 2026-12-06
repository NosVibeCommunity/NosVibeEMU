//! Stage 13: the type A kinds on the sum (`damage.md` §2.14).
//!
//! Each kind (bucket) its own multiplier, values within a kind added, floored after each (owner, 2026-12-04, R8;
//! V1, the 2024 guide). The soft defence pool reduces to 1 at −100 % or less (the 2011 guide, the reference server).

use content::RoundingChoice;
use effects::Bucket;

use super::scale;

/// The kinds on the sum, in the order they apply. The order changes nothing but the rounding.
pub const KINDS: [Bucket; 18] = [
    Bucket::TotalCommon,
    Bucket::TotalFamily,
    Bucket::TotalFairyBook,
    Bucket::TotalCatacombs,
    Bucket::TotalVsMonsterType,
    Bucket::TotalPveArea,
    Bucket::TotalPvpAttack,
    Bucket::TotalSkill,
    Bucket::TotalProcAttack,
    Bucket::TotalTattooProc,
    Bucket::TotalReceived,
    Bucket::TotalReceivedBelowUpgradeAll,
    Bucket::TotalReceivedBelowUpgradeMelee,
    Bucket::TotalReceivedBelowUpgradeRanged,
    Bucket::TotalReceivedBelowUpgradeMagic,
    Bucket::TotalPvpTaken,
    Bucket::TotalFinalCrit,
    Bucket::TotalFinalCritReceived,
];

/// The soft defence buckets: one pool, by attack kind and all.
pub const SOFT_DEFENCE: [Bucket; 4] = [
    Bucket::TotalSoftDefenceAll,
    Bucket::TotalSoftDefenceMelee,
    Bucket::TotalSoftDefenceRanged,
    Bucket::TotalSoftDefenceMagic,
];

/// One kind's multiplier: `⌊T × (1 + pct)⌋`.
#[must_use]
pub fn kind(total: i32, pct: i32, decrease: RoundingChoice) -> i32 {
    scale(total, pct, decrease)
}

/// The soft defence pool: at −100 % or less the hit deals 1, else its multiplier.
#[must_use]
pub fn soft_defence(total: i32, pool_pct: i32, decrease: RoundingChoice) -> i32 {
    if pool_pct <= -100 {
        return 1;
    }
    scale(total, pool_pct, decrease)
}
