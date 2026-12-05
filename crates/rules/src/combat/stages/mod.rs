//! The stages of the pipeline: each a small pure function of numbers, its rounding declared (plan §8.3, §8.5). The
//! pipeline ([`super::pipeline`]) gathers what each reads and calls them in order; the tests pin each one's rounding
//! at its boundaries. Sources and marks: `docs/spec/combat/damage.md` §2.

pub mod base;
pub mod crit;
pub mod defence;
pub mod element;
pub mod finish;
pub mod hit;
pub mod physical;
pub mod type_a;
pub mod type_b;
pub mod upgrade;

use content::RoundingChoice;

/// `value × (100 + pct) / 100`, rounded down; a decrease (`pct < 0`) rounds as `decrease` says. Saturates at the
/// bounds of `i32`. Source: the guides of 2011 and the reference server round down after every step; the 2024 guide
/// rounds decreases up (research §5, Q-new-9: the switch `decrease_rounding`).
#[must_use]
pub fn scale(value: i32, pct: i32, decrease: RoundingChoice) -> i32 {
    let rounding = if pct < 0 { decrease } else { RoundingChoice::Floor };
    scale_rounded(value, pct, rounding)
}

/// `value × (100 + pct) / 100`, rounded as `rounding` says. Saturates at the bounds of `i32`.
#[must_use]
pub fn scale_rounded(value: i32, pct: i32, rounding: RoundingChoice) -> i32 {
    if pct == 0 {
        return value;
    }
    let product = i64::from(value) * (100 + i64::from(pct));
    saturate(divide(product, 100, rounding))
}

/// `value × factor / 100`, rounded down (a share of a value: fairy damage, a percent of a defence).
#[must_use]
pub fn share(value: i32, pct: i32) -> i32 {
    saturate((i64::from(value) * i64::from(pct)).div_euclid(100))
}

/// `numerator / denominator` for a positive denominator, rounded as asked.
#[must_use]
pub const fn divide(numerator: i64, denominator: i64, rounding: RoundingChoice) -> i64 {
    match rounding {
        RoundingChoice::Floor => numerator.div_euclid(denominator),
        RoundingChoice::Ceil => {
            let quotient = numerator.div_euclid(denominator);
            if numerator.rem_euclid(denominator) == 0 {
                quotient
            } else {
                quotient + 1
            }
        }
    }
}

/// An `i64` within the bounds of `i32`.
#[must_use]
pub fn saturate(value: i64) -> i32 {
    i32::try_from(value.clamp(i64::from(i32::MIN), i64::from(i32::MAX))).unwrap_or(0)
}
