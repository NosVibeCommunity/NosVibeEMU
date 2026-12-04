//! The tattoos: each tattoo skill's effects, decoded as a tattoo (passive while held, procs by cast type). A tattoo
//! whose skill no design of the content names is inert.
//!
//! The tattoo's level does not change the skill's values: the reference server adds it to the card a "causes a card"
//! effect applies (25.1), which Phase 5 does when the proc fires; the sheet keeps the level in the source.

use effects::{CastType, Container};

use crate::stats::input::{Gear, StatsContent};
use crate::stats::sheet::{Source, StatSheet, TextRef};

/// Adds tattoo `index`.
pub(super) fn add(sheet: &mut StatSheet, index: usize, gear: &dyn Gear, content: &dyn StatsContent) {
    let Some((skill, tattoo_level)) = gear.tattoo(index) else {
        return;
    };
    let Some(def) = content.tattoo_skill(skill) else {
        return;
    };
    let level = sheet.holder.level;
    let index = u8::try_from(index).unwrap_or(u8::MAX);
    for (effect_index, slot) in (0u8..).zip(def.effects.iter()) {
        let container = Container::Tattoo {
            cast: CastType::from_code(slot.cast),
        };
        // The content decoded the slot as a skill's; a tattoo's container decides when it acts. A value the row
        // types as an id was checked when the skill loaded, so this cannot fail.
        let Ok(decoded) = effects::decode(slot.raw, container) else {
            continue;
        };
        let source = Source::Tattoo {
            index,
            skill,
            level: tattoo_level,
            effect: effect_index,
        };
        let text = TextRef::BCard { raw: slot.raw, level };
        for effect in decoded.effects() {
            sheet.effect(source, effect, text);
        }
    }
}
