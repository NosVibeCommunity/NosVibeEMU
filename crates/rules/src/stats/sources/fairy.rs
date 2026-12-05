//! The worn fairy: its element, and its rate into `element.fairy` (its definition's rate and the rate its instance
//! gained).
//!
//! Source: the reference server's element rate: the fairy's element, the definition's rate plus the instance's plus
//! the fairy-element effects (96.1, which the effects add to the same stat).

use content::ItemStats;
use effects::StatId;

use crate::stats::input::WornItem;
use crate::stats::sheet::{ItemPart, Source, StatSheet, Target};

/// Adds the fairy `def` worn as `worn`.
pub(super) fn add(sheet: &mut StatSheet, def: &ItemStats, worn: WornItem, source: &dyn Fn(ItemPart) -> Source) {
    let Some(element) = def.element else {
        return;
    };
    sheet.fairy = Some(element.element);
    let target = Target::Stat(StatId::ElementFairy);
    sheet.number(source(ItemPart::Definition), target, i32::from(element.rate));
    if let Some(rate) = worn.fairy_rate {
        sheet.number(source(ItemPart::FairyRate), target, i32::from(rate));
    }
}
