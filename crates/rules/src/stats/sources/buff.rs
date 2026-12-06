//! The running buffs: each active effect of a card on its holder (`docs/spec/combat/buffs.md` §3), resolved with the
//! level of its caster, not the holder's (catalogue §0; plan §8.4: the caster's level scales a buff). A player's
//! buffs join its sheet; a monster's make its overlay ([`StatSheet::rebuild_overlay`]), which the damage pipeline adds
//! to its kind's shared sheet (D88).
//!
//! Source: reference server, a buff's BCards join its holder's effects while it runs (`AddBuffBCards`), their values
//! scaled by the caster's level (`CasterLevel`).

use effects::Origin;

use crate::stats::input::Gear;
use crate::stats::sheet::{Source, StatSheet, TextRef};

/// Adds every active effect of the running buffs of `gear`.
pub(super) fn add(sheet: &mut StatSheet, gear: &dyn Gear) {
    for slot in (0..).map_while(|index| gear.buff(index)) {
        let source = Source::Buff {
            card: slot.card,
            level: slot.level,
            effect: slot.slot,
        };
        let text = match slot.effect.origin {
            Origin::BCard(raw) => TextRef::BCard {
                raw,
                level: slot.level,
            },
            Origin::Shell { .. } | Origin::Cellon { .. } => TextRef::Ours,
        };
        sheet.effect_at(source, &slot.effect, text, slot.level);
    }
}
