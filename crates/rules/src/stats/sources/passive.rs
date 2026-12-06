//! The learned passive skills: each one's effect slots, decoded as a tattoo's are (`effects::Container::Tattoo`:
//! passive while held, a proc by the slot's cast type), so they act as long as the skill is learned
//! (`docs/spec/stats/sheet.md` §3). A learned skill that is not passive adds nothing here; a slot that does not decode
//! is inert, as everywhere.
//!
//! Source: reference server, a passive skill's effects join its holder's permanent effects when it is learned and
//! leave when it is forgotten (the passive effects refresh after a skill is bought or sold).

use effects::{CastType, Container};

use crate::stats::input::{Gear, StatsContent};
use crate::stats::sheet::{Source, StatSheet, TextRef};

/// Adds every learned passive skill of `gear`.
pub(super) fn add(sheet: &mut StatSheet, gear: &dyn Gear, content: &dyn StatsContent) {
    let level = sheet.holder.level;
    for skill in (0..).map_while(|index| gear.skill(index)) {
        let Some(slots) = content.passive_skill(skill) else {
            continue;
        };
        for (effect_index, slot) in (0u8..).zip(slots.iter()) {
            let container = Container::Tattoo {
                cast: CastType::from_code(slot.cast),
            };
            // The values are typed alike in every container: a slot its skill decoded decodes here too.
            let Ok(decoded) = effects::decode(slot.raw, container) else {
                continue;
            };
            let source = Source::Passive {
                skill,
                effect: effect_index,
            };
            let text = TextRef::BCard { raw: slot.raw, level };
            for effect in decoded.effects() {
                sheet.effect(source, effect, text);
            }
        }
    }
}
