//! Stage 5: the base attack `G`, before defence (`damage.md` §2.5).
//!
//! `B0` (the roll and flat attack) → S-% and race shells, rounded up (owner: before defence; V1: the one value
//! rounded up) → the +15 (after S-% by default: V1 13:00) → soft damage (8.x, procced; before attack %: the
//! calculator, `damage.md` §8.3) → attack % of 103.x (owner: before defence) → factors (×N). Each multiplier floored
//! but S-%.

use content::{Combine, Plus15, RoundingChoice};

use super::{saturate, scale, scale_rounded};

/// `B1` and `B2`: S-% on `B0`, rounded as `rounding` says, and the +15 (`bonus`) after it or inside it.
#[must_use]
pub fn shell_and_bonus(b0: i32, s_pct: i32, bonus: i32, place: Plus15, rounding: RoundingChoice) -> (i32, i32) {
    match place {
        Plus15::AfterSPct => {
            let b1 = scale_rounded(b0, s_pct, rounding);
            (b1, b1.saturating_add(bonus))
        }
        Plus15::InsideSPct => {
            let b1 = scale_rounded(b0.saturating_add(bonus), s_pct, rounding);
            (b1, b1)
        }
    }
}

/// `B3`: soft damage on `B2`, when it is its own multiplier (floored); summed, it is counted in [`attack_pct`].
#[must_use]
pub fn soft(b2: i32, soft_pct: i32, how: Combine) -> i32 {
    match how {
        Combine::Separate => scale(b2, soft_pct, RoundingChoice::Floor),
        Combine::Summed => b2,
    }
}

/// `B4`: attack % (103.x) on `B3`, its own floored multiplier, or one multiplier summed with soft damage (research
/// §4.4, Q-new-7; separate by default). Factors (×N) come after ([`factor`]).
#[must_use]
pub fn attack_pct(b3: i32, attack_pct: i32, soft_pct: i32, how: Combine) -> i32 {
    match how {
        Combine::Separate => scale(b3, attack_pct, RoundingChoice::Floor),
        Combine::Summed => scale(b3, attack_pct.saturating_add(soft_pct), RoundingChoice::Floor),
    }
}

/// A "×N" factor (34.x, 35.x): a positive `n` multiplies, a negative one divides (the convention is open:
/// catalogue §6.1), 0 does nothing; rounded down.
#[must_use]
pub fn factor(value: i32, n: i32) -> i32 {
    match n {
        0 => value,
        n if n > 0 => saturate(i64::from(value) * i64::from(n)),
        n => saturate(i64::from(value).div_euclid(-i64::from(n))),
    }
}
