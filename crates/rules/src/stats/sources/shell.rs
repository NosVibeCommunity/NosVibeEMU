//! A worn item's shell lines: each line's option decoded with its value (`effects::decode::shell`), the option's
//! text from the client's constant strings. A line the shell upgrade raised counts `value + weight × the option's
//! upgrade bonus` (D148, `docs/spec/upgrades/shells.md` §5). A line whose option the content no longer has is inert (plan, "A removed
//! ... shell option").

use effects::decode::shell;
use ids::{TextKey, TextTable};

use crate::stats::input::{StatsContent, WornLines};
use crate::stats::sheet::{ItemPart, Source, StatSheet, TextRef};

/// Adds the shell lines of a worn item.
pub(super) fn add(
    sheet: &mut StatSheet,
    source: &dyn Fn(ItemPart) -> Source,
    lines: &dyn WornLines,
    content: &dyn StatsContent,
) {
    for line in 0..=u8::MAX {
        let Some((option, value, weight)) = lines.shell_line(usize::from(line)) else {
            break;
        };
        let Some(def) = content.shell_option(option) else {
            continue;
        };
        let value = crate::items::shells::line_value(value, weight, def.upgrade_bonus);
        let text = TextRef::Line {
            key: TextKey::new(TextTable::Client, def.text),
            value,
        };
        for effect in shell::decode(def.option, value).effects() {
            sheet.effect(source(ItemPart::Shell { line }), effect, text);
        }
    }
}
