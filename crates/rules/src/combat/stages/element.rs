//! Stage 11: the element damage `E` (`damage.md` §2.12).
//!
//! Only an attacker with an element deals any (a player: a worn fairy; every source).
//! `F = ⌊(G + 100) × rate⌋` with `G` the base before defence (every source but one reference server; V1 12:48: what
//! raises the base raises the element); `E0 = energies + F`; `E = ⌊⌊E0 × advantage⌋ × (1 − resistance)⌋`,
//! resistance at most 100 % (V1 12:13: 100 % or more, no element) and a negative one amplifying; then the element %
//! buckets and "element damage taken", each floored; never below 0.

use content::{Mismatch, RoundingChoice};

use super::{saturate, scale, share};

/// The numbers the element reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ElementInputs {
    /// The base before defence (`G`).
    pub base: i32,
    /// The element rate, percent (fairy, SP points, procs).
    pub rate: i32,
    /// The flat energies of the attacker's element (7.x of it and "all").
    pub energies: i32,
    /// Whether the skill's element is the attacker's (a neutral skill with a fairy is a mismatch).
    pub matches: bool,
    /// The advantage of the attacker's element on the target's, percent.
    pub advantage_pct: i32,
    /// The target's resistance to it, less what the attacker pierces, percent.
    pub resistance: i32,
    /// The attacker's element damage % (by element and all).
    pub element_pct: i32,
    /// The target's element damage taken %, when it scales the element part.
    pub taken_pct: i32,
}

/// The fairy damage `F`: `⌊(G + 100) × rate⌋`, or 0 on a mismatch unless every part stays.
#[must_use]
pub fn fairy(inputs: &ElementInputs, mismatch: Mismatch) -> i32 {
    if !inputs.matches && mismatch != Mismatch::Everything {
        return 0;
    }
    share(inputs.base.saturating_add(100), inputs.rate)
}

/// `E0`: the energies and the fairy damage; the energies are lost on a mismatch only when nothing stays.
#[must_use]
pub fn before_advantage(inputs: &ElementInputs, fairy: i32, mismatch: Mismatch) -> i32 {
    let energies = if !inputs.matches && mismatch == Mismatch::Nothing {
        0
    } else {
        inputs.energies
    };
    energies.saturating_add(fairy)
}

/// `⌊E0 × advantage⌋`.
#[must_use]
pub fn advantage(e0: i32, pct: i32) -> i32 {
    share(e0, pct)
}

/// `⌊E × (1 − resistance)⌋`: 0 from 100 % up; a negative resistance amplifies.
#[must_use]
pub fn resisted(value: i32, resistance: i32) -> i32 {
    if resistance >= 100 {
        return 0;
    }
    saturate((i64::from(value) * (100 - i64::from(resistance))).div_euclid(100))
}

/// The element % and the damage taken, each floored, never below 0.
#[must_use]
pub fn finished(value: i32, inputs: &ElementInputs, decrease: RoundingChoice) -> i32 {
    let raised = scale(value, inputs.element_pct, decrease);
    scale(raised, inputs.taken_pct, decrease).max(0)
}
