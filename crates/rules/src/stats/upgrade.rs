//! The upgrade lead's bonus: what the damage pipeline (Phase 5) adds to the weapon's damage, or to the armour's
//! defence, when one side's upgrade is above the other's. The sheet carries each weapon's and the armour's upgrade
//! (and `attack.level` / `defence.level`, 3.5 and 9.5); the lead is computed per hit.
//!
//! Source: the owner's damage research §4.1, step 2: +1 to +10 as both reference servers and the findings have them;
//! +11, +12, +13 from the official game (220 %, 245 %, 300 %), which wins over the reference data
//! (`docs/plan/phase-4.md`, Sources): +11 read in the official client's item window (owner, 2026-12-06: "+220%"),
//! below the 225 % of the Act 10 patch notes; +12 and +13 from the patch notes.

/// The bonus in percent of an upgrade lead from 0 to 13.
pub const UPGRADE_BONUS_PCT: [u16; 14] = [0, 10, 15, 22, 32, 43, 54, 65, 90, 120, 200, 220, 245, 300];

/// The highest lead the table has: equipment goes to +13.
pub const MAX_UPGRADE_LEAD: i32 = 13;

/// The bonus in percent of an upgrade lead: 0 for none or a negative lead (the other side gains), the +13 value
/// above 13.
#[must_use]
pub const fn upgrade_bonus_pct(lead: i32) -> u16 {
    let index = if lead <= 0 {
        0
    } else if lead >= MAX_UPGRADE_LEAD {
        MAX_UPGRADE_LEAD as usize
    } else {
        lead as usize
    };
    UPGRADE_BONUS_PCT[index]
}
