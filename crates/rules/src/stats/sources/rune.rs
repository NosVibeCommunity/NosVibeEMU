//! A worn item's carved rune lines: each rune at its tier, as the content decoded it (rune lines are BCards). A line
//! whose rune or tier the content no longer has is inert.

use crate::stats::input::{StatsContent, WornLines};
use crate::stats::sheet::{ItemPart, Source, StatSheet, TextRef};

/// Adds the carved rune lines of a worn item.
pub(super) fn add(
    sheet: &mut StatSheet,
    source: &dyn Fn(ItemPart) -> Source,
    lines: &dyn WornLines,
    content: &dyn StatsContent,
) {
    let level = sheet.holder.level;
    for line in 0..=u8::MAX {
        let Some((rune, tier)) = lines.rune_line(usize::from(line)) else {
            break;
        };
        let Some(at_tier) = content.rune(rune).and_then(|def| def.at_tier(tier)) else {
            continue;
        };
        let text = TextRef::BCard {
            raw: at_tier.raw,
            level,
        };
        for effect in at_tier.decoded.effects() {
            sheet.effect(source(ItemPart::Rune { line }), effect, text);
        }
    }
}
