//! Stage 6: the target's defence `V` (`damage.md` §2.6).
//!
//! `V = ⌊⌊(defence + armour bonus) × (1 + buff %)⌋ × (1 − ignored %)⌋ × (1 + shell %)`, each floored, never below 0:
//! the buff group and the shell group are two multipliers (the 2011 guide's example 101 → 126 → 151; the reference
//! server). Factors (×N) multiply the buffed defence; "defence counts as 0" makes it 0.

use content::RoundingChoice;

use super::scale;

/// The numbers the defence reads.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct DefenceInputs {
    /// The defence against the attack kind, and flat effects of the hit.
    pub defence: i32,
    /// The armour's gain from a negative upgrade lead.
    pub armour_bonus: i32,
    /// The buff group's percent (`dmg.defence.pct` and by kind).
    pub buff_pct: i32,
    /// The percent of it the attacker ignores.
    pub ignored_pct: i32,
    /// The shell group's percent.
    pub shell_pct: i32,
    /// "Defence counts as 0".
    pub nullified: bool,
}

/// The buffed defence (before factors): `⌊(defence + armour bonus) × (1 + buff %)⌋`, 0 when nullified.
#[must_use]
pub fn buffed(inputs: &DefenceInputs, decrease: RoundingChoice) -> i32 {
    if inputs.nullified {
        return 0;
    }
    scale(
        inputs.defence.saturating_add(inputs.armour_bonus),
        inputs.buff_pct,
        decrease,
    )
}

/// The defence after factors: the part ignored, then the shell group; never below 0.
#[must_use]
pub fn finished(buffed: i32, inputs: &DefenceInputs, decrease: RoundingChoice) -> i32 {
    let ignored = scale(buffed, inputs.ignored_pct.saturating_neg(), decrease);
    scale(ignored, inputs.shell_pct, decrease).max(0)
}
