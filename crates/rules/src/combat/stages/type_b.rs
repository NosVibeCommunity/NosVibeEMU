//! Stage 10: type B, the factors on the physical damage and morale (`damage.md` §2.11).
//!
//! Damage taken by attack kind and from combos (15.x on the target), the range penalty of ranged attacks at close
//! range, damage by distance (Hawk Eye): each its own floored factor, on `N + M` (owner: the range penalty and the
//! boss reduction also cut morale; V1, the 2024 guide) or on `N` alone (the switch `morale_in_type_b`).

use content::{RangePenalty, RoundingChoice};

use super::scale;

/// What the factors act on: `N + M`, or `N` with `M` added after them.
#[must_use]
pub const fn bracket(physical: i32, morale: i32, morale_inside: bool) -> i32 {
    if morale_inside {
        physical.saturating_add(morale)
    } else {
        physical
    }
}

/// Whether the range penalty applies: a ranged attack within its distance, unless an effect lifts it.
#[must_use]
pub const fn range_penalised(ranged: bool, distance: u16, penalty: &RangePenalty, lifted: bool) -> bool {
    ranged && !lifted && distance <= penalty.max_distance as u16
}

/// One factor of the bracket.
#[must_use]
pub fn factor(value: i32, pct: i32, decrease: RoundingChoice) -> i32 {
    scale(value, pct, decrease)
}

/// After the factors: morale added when it was not inside.
#[must_use]
pub const fn after(bracket: i32, morale: i32, morale_inside: bool) -> i32 {
    if morale_inside {
        bracket
    } else {
        bracket.saturating_add(morale)
    }
}
