//! A worn item's shell lines: each line's option decoded with its value (`effects::decode::shell`), the option's
//! text from the client's constant strings. A line whose option the content no longer has is inert (plan, "A removed
//! ... shell option").

use effects::decode::shell;
use ids::{EquipSlot, TextKey, TextTable};

use crate::stats::input::{Gear, StatsContent};
use crate::stats::sheet::{ItemPart, Source, StatSheet, TextRef};

/// Adds the shell lines of the item worn in `slot`.
pub(super) fn add(
    sheet: &mut StatSheet,
    slot: EquipSlot,
    source: &dyn Fn(ItemPart) -> Source,
    gear: &dyn Gear,
    content: &dyn StatsContent,
) {
    for line in 0..=u8::MAX {
        let Some((option, value)) = gear.shell_line(slot, usize::from(line)) else {
            break;
        };
        let Some(def) = content.shell_option(option) else {
            continue;
        };
        let text = TextRef::Line {
            key: TextKey::new(TextTable::Client, def.text),
            value,
        };
        for effect in shell::decode(def.option, value).effects() {
            sheet.effect(source(ItemPart::Shell { line }), effect, text);
        }
    }
}
