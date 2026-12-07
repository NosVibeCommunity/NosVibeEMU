//! Carved runes: the lines each carving step gives (`docs/spec/upgrades/runes.md`, `docs/spec/items/commands.md`).
//!
//! Source: reference server, its rune generation (each level's step is a plain or a power rune; a rune of the step's
//! kind and the item's side drawn by weight; a rune held goes one tier up, a new one starts at tier 1; a side full of
//! runes of the kind draws among those it has). Not its defect: a rune at its last tier is never drawn (the reference
//! draws again, and spins when every rune is at its top), so a step with nothing left to draw carves nothing.

use content::{RuneDef, Runes};
use ids::RuneId;

/// A carved line: the rune and its tier, from 1.
pub type Line = (RuneId, u8);

fn tiers(rune: &RuneDef) -> u8 {
    u8::try_from(rune.tiers.len()).unwrap_or(u8::MAX)
}

/// Carves the step of level `level` on an item of a side (`armor`; `wand` for a mage's main weapon) holding `lines`:
/// the rune drawn (one number below the total weight), raised (and moved last) or added last in `lines`. The rune and
/// its tier after;
/// `None` when the content has no such step or nothing is left to draw (no number drawn then).
pub fn step(
    table: &Runes,
    armor: bool,
    wand: bool,
    level: u8,
    lines: &mut Vec<Line>,
    below: &mut dyn FnMut(u64) -> u64,
) -> Option<Line> {
    let step = table.level(level)?;
    let power = step.power;
    let kind_count = lines
        .iter()
        .filter(|line| table.rune(line.0).is_some_and(|rune| rune.power == power))
        .count();
    let limits = table.limits(armor);
    let most = usize::from(if power { limits.powers } else { limits.lines });
    // A full side draws again among the runes the item has.
    let full = kind_count >= most;
    let held: &[Line] = lines;
    let tier_held = |id: RuneId| held.iter().find(|line| line.0 == id).map(|line| line.1);
    let open = |rune: &&RuneDef| {
        rune.armor == armor
            && rune.power == power
            && rune.weight > 0
            && rune.wand.is_none_or(|only| only == wand || armor)
            && (!full || tier_held(rune.id).is_some())
            && tier_held(rune.id).is_none_or(|tier| tier < tiers(rune))
    };
    let total: u64 = table
        .runes()
        .iter()
        .filter(open)
        .map(|rune| u64::from(rune.weight))
        .sum();
    if total == 0 {
        return None;
    }
    let mut roll = below(total);
    let id = table
        .runes()
        .iter()
        .filter(open)
        .find(|rune| {
            let hit = roll < u64::from(rune.weight);
            roll = roll.saturating_sub(u64::from(rune.weight));
            hit
        })?
        .id;
    // A rune held goes a tier up and moves last: the newest step is always the last line of its kind, which is what
    // the solvent undoes ([`undo`]; council P7B U14: raised in place, the solvent took a tier off another rune).
    let line = match lines.iter().position(|line| line.0 == id) {
        Some(at) => {
            let (id, tier) = lines.remove(at);
            (id, tier + 1)
        }
        None => (id, 1),
    };
    lines.push(line);
    Some(line)
}

/// Carves runes to `level` from none: each step from 1 in turn ([`step`]).
pub fn carve(table: &Runes, armor: bool, wand: bool, level: u8, below: &mut dyn FnMut(u64) -> u64) -> Vec<Line> {
    let mut lines = Vec::new();
    for at in 1..=level {
        step(table, armor, wand, at, &mut lines, below);
    }
    lines
}

/// Whether a step at `level` on an item of a side holding `lines` can draw a rune: the bounded draw (no spin) tells
/// before anything is spent that the item is at its top.
#[must_use]
pub fn can_step(table: &Runes, armor: bool, wand: bool, level: u8, lines: &[Line]) -> bool {
    let mut probe = lines.to_vec();
    let mut drew = false;
    step(table, armor, wand, level, &mut probe, &mut |_| {
        drew = true;
        0
    });
    drew
}

/// Undoes the newest step of an item carved to `level` holding `lines` (the solvent): one tier off the last line of
/// the step's kind (plain or power; a line at tier 1 is removed). Whether a line changed.
pub fn undo(table: &Runes, level: u8, lines: &mut Vec<Line>) -> bool {
    let power = table.level(level).is_some_and(|step| step.power);
    let Some(index) = lines
        .iter()
        .rposition(|line| table.rune(line.0).is_some_and(|rune| rune.power == power))
        .or_else(|| lines.len().checked_sub(1))
    else {
        return false;
    };
    match lines.get_mut(index) {
        Some(line) if line.1 > 1 => line.1 -= 1,
        Some(_) => {
            lines.remove(index);
        }
        None => return false,
    }
    true
}
