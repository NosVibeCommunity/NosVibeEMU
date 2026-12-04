//! The tattoos: each tattoo skill's effects as the content decoded them for a tattoo (`View::tattoo_effects`: passive
//! while held, procs by cast type). A tattoo whose skill no design of the content names is inert.
//!
//! The tattoo's level does not change the skill's values: the reference server adds it to the card a "causes a card"
//! effect applies (25.1), which Phase 5 does when the proc fires; the sheet keeps the level in the source.

use crate::stats::input::{Gear, StatsContent};
use crate::stats::sheet::{Source, StatSheet, TextRef};

/// Adds tattoo `index`.
pub(super) fn add(sheet: &mut StatSheet, index: usize, gear: &dyn Gear, content: &dyn StatsContent) {
    let Some((skill, tattoo_level)) = gear.tattoo(index) else {
        return;
    };
    let Some(slots) = content.tattoo_effects(skill) else {
        return;
    };
    let level = sheet.holder.level;
    let index = u8::try_from(index).unwrap_or(u8::MAX);
    for (effect_index, slot) in (0u8..).zip(slots.iter()) {
        let source = Source::Tattoo {
            index,
            skill,
            level: tattoo_level,
            effect: effect_index,
        };
        let text = TextRef::BCard { raw: slot.raw, level };
        for effect in slot.decoded.effects() {
            sheet.effect(source, effect, text);
        }
    }
}
