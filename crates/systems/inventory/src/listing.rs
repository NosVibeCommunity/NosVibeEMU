//! What the client is shown of a player's items: the pockets at world entry (`exts`, then `inv` per pocket), one
//! slot after a change (`ivn`), and the equipment window (`equip`) at every map join and after every change
//! (`docs/spec/items/packets.md` §1–2).
//!
//! Nothing here allocates: entries are `Copy` values written into arrays on the stack and lent to the packet.

use crate::Reads;
use content::ItemStats;
use game_api::items::{Inventory, ItemInstance, ItemPlace, POCKET_SLOTS};
use game_api::{Ctx, PlayerKey};
use ids::{EquipSlot, ItemKind, Pocket};
use packets::items::{PocketEntry, PocketList, PocketSizes, PocketSlot};
use packets::world::{EquipmentList, EquippedItem, EquippedItems, UpgradeRarity};
use std::borrow::Cow;

/// The pockets `inv` lists at world entry, in the order sent.
///
/// Source: reference server, the startup inventory (equipment, main, etc, miniland, specialist, costume).
pub const LISTED: [Pocket; 6] = [
    Pocket::Equipment,
    Pocket::Main,
    Pocket::Etc,
    Pocket::Miniland,
    Pocket::Specialist,
    Pocket::Costume,
];

/// The pockets' sizes `exts` gives: the base 48 of each, no raid pocket.
///
/// Source: reference server, inventory extensions packet (its slots per pocket without backpacks; backpacks are
/// Phase 6, `docs/spec/items/instances.md` §3).
pub const SIZES: PocketSizes = PocketSizes {
    unknown_0: 0,
    equipment: POCKET_SLOTS as u16,
    main: POCKET_SLOTS as u16,
    etc: POCKET_SLOTS as u16,
    raid: 0,
};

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

/// World entry slot "inventory extensions": `exts`.
pub fn send_sizes(ctx: &mut Ctx<'_>, player: PlayerKey) {
    ctx.send(player, &SIZES);
}

/// World entry slot "inventory": one `inv` per pocket of [`LISTED`], each with its items by slot (`inv <pocket>`
/// alone for an empty one).
///
/// Source: reference server, the startup inventory (every pocket sent, empty ones too).
pub fn send_pockets(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let view = ctx.view::<Reads>();
    let mut entries = [PocketEntry::Empty { slot: 0 }; POCKET_SLOTS as usize];
    for pocket in LISTED {
        let Some(p) = ctx.player(player) else {
            return;
        };
        let mut count = 0;
        for (slot, item) in p.items().pocket(pocket) {
            if let Some(entry) = entries.get_mut(count) {
                *entry = self::entry(pocket, slot, item, view.item(item.vnum), true);
                count += 1;
            }
        }
        let items = entries.get(..count).unwrap_or_default();
        ctx.send(
            player,
            &PocketList {
                pocket,
                items: Cow::Borrowed(items),
            },
        );
    }
}

/// `ivn` for a pocket slot as it is now: its item, or emptied. Nothing for a worn place (the client's equipment
/// window is `equip`).
pub fn send_slot(ctx: &mut Ctx<'_>, player: PlayerKey, place: ItemPlace) {
    let ItemPlace::Pocket(pocket, slot) = place else {
        return;
    };
    let view = ctx.view::<Reads>();
    let Some(p) = ctx.player(player) else {
        return;
    };
    let entry = p.items().get(place).map_or(PocketEntry::Empty { slot }, |item| {
        self::entry(pocket, slot, item, view.item(item.vnum), false)
    });
    ctx.send(player, &PocketSlot { pocket, entry });
}

/// On `PocketSlotChanged` (another system changed a slot: a shop, a craft): [`send_slot`].
pub fn on_slot_changed(ctx: &mut Ctx<'_>, event: &game_api::Event) {
    if let game_api::Event::PocketSlotChanged { player, pocket, slot } = *event {
        send_slot(ctx, player, ItemPlace::Pocket(pocket, slot));
    }
}

/// The `equip` line of an inventory: the main weapon's and the armour's upgrade and rarity, then each worn item by
/// slot, written into `buffer`.
///
/// Source: reference server, "refresh equipment" (each worn item: its slot, number, rarity, upgrade, `0`, carved rune
/// level).
#[must_use]
pub fn equipment<'b>(items: &Inventory, buffer: &'b mut [EquippedItem; EquipSlot::COUNT]) -> EquippedItems<'b> {
    let marks = |slot| {
        items
            .worn_in(slot)
            .and_then(|item| UpgradeRarity::new(item.upgrade, item.rarity.get()))
            .unwrap_or(UpgradeRarity::NONE)
    };
    let mut count = 0;
    for (slot, item) in items.worn() {
        if let Some(entry) = buffer.get_mut(count) {
            *entry = EquippedItem {
                slot: slot.code(),
                item: item.vnum,
                rarity: item.rarity.get(),
                upgrade: u16::from(item.upgrade),
                unknown_4: 0,
                rune_upgrade: rune_level(item),
            };
            count += 1;
        }
    }
    let worn: &'b [EquippedItem] = buffer.get(..count).unwrap_or_default();
    EquippedItems {
        main_weapon: marks(EquipSlot::MainWeapon),
        armor: marks(EquipSlot::Armor),
        items: (!worn.is_empty()).then_some(EquipmentList(Cow::Borrowed(worn))),
    }
}

/// Map join slot "equipment", and after every change of what is worn: `equip`.
pub fn send_equipment(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let mut buffer = [EMPTY_EQUIPPED; EquipSlot::COUNT];
    let Some(p) = ctx.player(player) else {
        return;
    };
    let packet = equipment(p.items(), &mut buffer);
    ctx.send(player, &packet);
}

/// A placeholder of the `equip` buffer.
const EMPTY_EQUIPPED: EquippedItem = EquippedItem {
    slot: 0,
    item: ids::ItemVnum::new(0),
    rarity: 0,
    upgrade: 0,
    unknown_4: 0,
    rune_upgrade: 0,
};
