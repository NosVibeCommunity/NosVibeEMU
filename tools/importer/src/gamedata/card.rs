//! `Card.dat` rows to `[[card]]` documents (`docs/spec/content/import.md` §5). Source: the reference server's card
//! reader; the category and disposition codes are the client's own (`Card.dat`'s `KIT` tables name them: general,
//! magic, poison, disease; good, neutral, bad).

use super::block::Block;
use super::slots::{self, Slot, Stored};
use crate::dat::{DataError, Notes, Take};
use content::{CardDoc, CardEffectDoc, Category, Disposition, Element, OnExpiry};
use std::collections::BTreeMap;

/// The file.
pub const FILE: &str = "Card.dat";

/// The cards that survive a logout with their time left (and a death): server-side data, the reference server's
/// one-hour item buffs ("keep on logout": Ancelloan's blessing 121, the guardian angel 122, the fairy booster 131,
/// the soulstone blessing 146, the ice flower 340, the fairy experience potion 393; `docs/spec/combat/buffs.md` §5).
pub const SAVED: [u16; 6] = [121, 122, 131, 146, 340, 393];

/// The cards that survive a death without being saved: server-side data, the reference server's "not removed on
/// death" buffs (the Tart Harpdem level 684).
pub const KEPT_ON_DEATH: [u16; 1] = [684];

/// The cards that survive a specialist change (transforming, turning back) besides the saved and kept-on-death ones:
/// server-side data, the reference server's buffs given with "not removed on specialist change" (the Act 10 armours'
/// and bracelets' owner-only buffs 4310–4316). Its "big" buffs (the saved cards and the kept-on-death card) survive
/// the change as well: its removal keeps them; the content's `kept_on_specialist_change` follows from `saved` and
/// `kept_on_death` (decision D114 of `docs/plan/phase-6.md`).
pub const KEPT_ON_SPECIALIST_CHANGE: [u16; 7] = [4310, 4311, 4312, 4313, 4314, 4315, 4316];

/// A card's document from its block.
///
/// # Errors
///
/// A row that is missing or not numbers.
pub fn card(mut block: Block<'_>, notes: &mut Notes) -> Result<CardDoc, DataError> {
    let start = block.line();
    let mut vnum = block.take("VNUM")?;
    let id = vnum.get(0);
    let id = u16::try_from(id).map_err(|_| block.error(start, format!("card number {id}")))?;
    let Some((name, _)) = block.key("NAME") else {
        return Err(block.error(start, format!("card {id} has no name key")));
    };
    let description = block.key("DESC").map(|(key, _)| key);
    let mut group = block.take("GROUP")?;
    let mut style = block.take("STYLE")?;
    let mut effect = block.take("EFFECT")?;
    let mut time = block.take("TIME")?;
    let mut last = block.take("LAST")?;
    let mut first = block.take("1ST")?;
    let mut second = block.take("2ST")?;
    let mut unknown = BTreeMap::new();
    let category = match style.get(0) {
        0 => Category::None,
        1 => Category::Magic,
        2 => Category::Poison,
        3 => Category::Disease,
        _ => {
            style.keep();
            Category::None
        }
    };
    let disposition = match style.get(1) {
        0 => Disposition::Good,
        1 => Disposition::Neutral,
        2 => Disposition::Bad,
        _ => {
            style.keep();
            Disposition::Good
        }
    };
    let element = match style.get(2) {
        0 => None,
        1 => Some(Element::Fire),
        2 => Some(Element::Water),
        3 => Some(Element::Light),
        4 => Some(Element::Shadow),
        _ => {
            style.keep();
            None
        }
    };
    let constant = match style.get(3) {
        0 => false,
        1 => true,
        _ => {
            style.keep();
            false
        }
    };
    let on_expiry = match last.get(0) {
        0 => None,
        card => Some(OnExpiry {
            card: u16::try_from(card).unwrap_or_else(|_| {
                last.keep();
                0
            }),
            chance: last.int(1),
        }),
    };
    let doc = CardDoc {
        id,
        name,
        description,
        level: group.int(1),
        group: group.int(0),
        icon: effect.int(1),
        visual_effect: effect.int(0),
        duration: time.int(0),
        disposition,
        category,
        element,
        partner_level: style.int(4),
        constant,
        saved: SAVED.contains(&id),
        kept_on_death: KEPT_ON_DEATH.contains(&id),
        kept_on_specialist_change: KEPT_ON_SPECIALIST_CHANGE.contains(&id),
        side_effects_delay: time.int(1),
        on_expiry,
        effects: effects(&mut first, 3),
        side_effects: effects(&mut second, 2),
        unknown: BTreeMap::new(),
    };
    for take in [vnum, group, style, effect, time, last, first, second] {
        take.finish(&mut unknown, notes);
    }
    let mut doc = doc;
    doc.unknown = unknown;
    block.finish(&mut doc.unknown, notes)?;
    Ok(doc)
}

/// A row of `slots` slots of (type, sub-type, chance, interval, first, second), kept when not written exactly.
fn effects(row: &mut Take, count: usize) -> Vec<CardEffectDoc> {
    let mut effects = Vec::new();
    // A slot after an empty one: the list cannot say where it was.
    let mut gap = false;
    for slot in 0..count {
        let at = slot * 6;
        let stored = Stored {
            kind: row.get(at),
            sub: row.get(at + 1),
            first: row.get(at + 4),
            second: row.get(at + 5),
            cast: 0,
        };
        let (chance, interval) = (row.get(at + 2), row.get(at + 3));
        match slots::convert(stored) {
            Slot::Empty => {
                gap = true;
                // A chance or an interval on an empty slot has no effect to carry it: its row keeps them.
                if chance != 0 || interval != 0 {
                    row.keep();
                }
            }
            Slot::Effect { written, exact } => {
                let (Ok(chance), Ok(interval)) = (i32::try_from(chance), u16::try_from(interval)) else {
                    row.keep();
                    continue;
                };
                if !exact {
                    row.keep();
                }
                if gap {
                    row.keep();
                }
                effects.push(CardEffectDoc {
                    bcard: written.bcard,
                    first: written.first,
                    second: written.second,
                    scale: written.scale,
                    second_scale: written.second_scale,
                    interval,
                    chance,
                });
            }
            Slot::Unwritable => row.keep(),
        }
    }
    effects
}
