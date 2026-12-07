//! How a pocket slot is written for the client (`inv`, `ivn`): one function for every system that answers a slot (the
//! inventory's listing, the upgrades' answers), so the two cannot diverge (PR #19 B3; `docs/spec/items/packets.md`
//! §1–2). Nothing here allocates.

use content::ItemStats;
use ids::{EquipSlot, ItemKind, Pocket};
use packets::items::PocketEntry;
use world::items::ItemInstance;

/// The sub-type of the equipment items whose `ivn` line carries their binding (`1` when bound).
///
/// Source: reference server, inventory add packet of the equipment pocket (`ItemSubType == 7`).
pub const BOUND_MARK_SUB_KIND: u8 = 7;

/// Whether `stats` is a specialist card's.
fn is_card(stats: Option<&ItemStats>) -> bool {
    stats.is_some_and(|stats| stats.kind == ItemKind::Specialist)
}

/// The carved rune level of an item, `0` without runes.
#[must_use]
pub fn rune_level(item: &ItemInstance) -> u8 {
    item.lines
        .as_deref()
        .and_then(|lines| lines.runes.as_ref())
        .map_or(0, |runes| runes.level)
}

/// How a pocket slot holding `item` is written: `listed` for `inv` (a specialist card without its rune part), else
/// for `ivn`. `stats` is the item's definition, `None` for an inert item (its definition was removed: it is still
/// listed, the client draws it from its own files).
///
/// Source: reference server, the startup inventory (`inv`) and the inventory add packet (`ivn`): the equipment
/// pocket's lines carry the carved rune level, a specialist card's its stone upgrade (its perfections) and `ivn` a
/// sub-type 7 item's binding; the main and etc pockets' lines the amount; a destroyed card's rarity is −2 (council
/// P7B U12).
#[must_use]
pub fn entry(pocket: Pocket, slot: u8, item: &ItemInstance, stats: Option<&ItemStats>, listed: bool) -> PocketEntry {
    match pocket {
        Pocket::Equipment => {
            let card = is_card(stats);
            let worn_with_runes = stats.and_then(|stats| stats.slot).is_none_or(|slot| {
                matches!(
                    slot,
                    EquipSlot::MainWeapon | EquipSlot::SecondaryWeapon | EquipSlot::Armor
                )
            });
            let marked = !listed
                && !card
                && item.bound.is_some()
                && stats.is_some_and(|stats| stats.sub_kind == BOUND_MARK_SUB_KIND);
            let runes = match (listed, card) {
                (true, true) => None,
                (true, false) => Some(rune_level(item)),
                (false, _) => Some(if worn_with_runes && !card { rune_level(item) } else { 0 }),
            };
            PocketEntry::Gear {
                slot,
                item: item.vnum,
                rarity: item.listed_rarity(),
                upgrade: u16::from(item.upgrade),
                extra: if card {
                    item.specialist().perfection.count
                } else {
                    u8::from(marked)
                },
                runes,
            }
        }
        Pocket::Main | Pocket::Etc => PocketEntry::Stack {
            slot,
            item: item.vnum,
            amount: item.amount,
        },
        Pocket::Miniland => PocketEntry::Miniland {
            slot,
            item: item.vnum,
            amount: item.amount,
        },
        Pocket::Specialist => PocketEntry::Card {
            slot,
            item: item.vnum,
            rarity: item.listed_rarity(),
            upgrade: item.upgrade,
            extra: item.specialist().perfection.count,
        },
        Pocket::Costume => PocketEntry::Card {
            slot,
            item: item.vnum,
            rarity: item.rarity.get(),
            upgrade: item.upgrade,
            extra: 0,
        },
    }
}
