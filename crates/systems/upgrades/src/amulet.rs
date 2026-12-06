//! The amulet a player wears and its charges (D145: `Lines::charges`): the reinforcement amulet of the equipment
//! upgrade and the rarity amulets spend one a use.

use crate::Reads;
use crate::attempt::{self, Answer};
use game_api::items::{ItemEvent, ItemEventKind, ItemPlace};
use game_api::{Ctx, Event, PlayerKey};
use ids::{EquipSlot, ItemVnum};
use packets::buffs::{BuffCell, BuffShown};
use packets::entity::EntityRef;
use packets::ui::Modal;
use packets::world::{EquipmentList, EquippedItem, EquippedItems, UpgradeRarity};
use std::borrow::Cow;
use std::fmt::Write as _;

/// The card `bf` shows an amulet's charges with.
///
/// Source: reference server, the amulet buff packet (`bf <type> <id> <charges>.62.<uses> <level>`).
pub const AMULET_CARD: u16 = 62;

/// The worn amulet, if any.
#[must_use]
pub fn worn(ctx: &Ctx<'_>, player: PlayerKey) -> Option<ItemVnum> {
    ctx.player(player)?
        .items()
        .worn_in(EquipSlot::Amulet)
        .map(|item| item.vnum)
}

/// The charges left of the worn amulet: its own (`Lines::charges`), else a new one's (the content's `uses`, at
/// least 1).
#[must_use]
pub fn charges(ctx: &Ctx<'_>, player: PlayerKey) -> u16 {
    let Some(item) = ctx.player(player).and_then(|p| p.items().worn_in(EquipSlot::Amulet)) else {
        return 0;
    };
    item.lines
        .as_deref()
        .and_then(|lines| lines.charges)
        .unwrap_or_else(|| {
            let uses = ctx
                .view::<Reads>()
                .item_attributes(item.vnum)
                .and_then(|attributes| attributes.uses)
                .unwrap_or(1);
            u16::try_from(uses.max(1)).unwrap_or(u16::MAX)
        })
}

/// Spends one charge of the worn amulet (source `source`): a `changed` event with `{"charges":[before,after]}` and its
/// `bf` held; the last one destroys it (a `destroyed` event, the `equip` line and the reference's modal held, then
/// `Event::TakenOff`). The charges left.
///
/// Source: reference server, the upgrade and gambling handlers (the amulet's durability less one, its buff packet;
/// at 0 removed from the equipment with the "expired" modal).
pub fn spend_charge(ctx: &mut Ctx<'_>, player: PlayerKey, source: &str) -> u16 {
    let before = charges(ctx, player);
    let after = before.saturating_sub(1);
    let now = ctx.now();
    let place = ItemPlace::Worn(EquipSlot::Amulet);
    let Some(p) = ctx.player_mut(player) else { return 0 };
    let (character, level) = (p.character(), p.levels.level);
    let items = p.items_mut();
    let Some(amulet) = items.get_mut(place) else { return 0 };
    let (id, vnum) = (amulet.id, amulet.vnum);
    let mut detail = attempt::Detail::new();
    let _ = write!(detail, "{{\"charges\":[{before},{after}]}}");
    if after > 0 {
        amulet.lines.get_or_insert_with(Box::default).charges = Some(after);
    } else {
        items.remove(place);
    }
    items.log(ItemEvent {
        at: now,
        kind: if after > 0 {
            ItemEventKind::Changed
        } else {
            ItemEventKind::Destroyed
        },
        item: Some(id),
        vnum,
        amount: 1,
        source: source.into(),
        detail: Some(detail.as_str().into()),
    });
    let uses = ctx
        .view::<Reads>()
        .item_attributes(vnum)
        .and_then(|attributes| attributes.uses)
        .unwrap_or(0);
    let mut answer = Answer::new(ctx, player);
    answer.hold().send(&BuffShown {
        entity: EntityRef::player(character),
        buff: BuffCell {
            charge: u32::from(after),
            card: AMULET_CARD,
            time: if after > 0 { u64::from(uses) } else { 0 },
        },
        level,
    });
    if after == 0 {
        send_equipment(ctx, player);
        Answer::new(ctx, player).hold().send(&Modal {
            kind: 1,
            message: packets::chat::ChatText::new(crate::messages::AMULET_SPENT),
        });
        ctx.emit(Event::TakenOff {
            player,
            slot: EquipSlot::Amulet,
        });
    } else {
        ctx.emit(Event::ItemChanged { player, instance: id });
    }
    after
}

/// The `equip` line, held: the main weapon's and the armour's marks, then each worn item (the inventory listing's
/// rule, `docs/spec/items/packets.md` §2).
fn send_equipment(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(p) = ctx.player(player) else { return };
    let items = p.items();
    let marks = |slot| {
        items
            .worn_in(slot)
            .and_then(|item| UpgradeRarity::new(item.upgrade, item.rarity.get()))
            .unwrap_or(UpgradeRarity::NONE)
    };
    let mut buffer = [EquippedItem {
        slot: 0,
        item: ItemVnum::new(0),
        rarity: 0,
        upgrade: 0,
        unknown_4: 0,
        rune_upgrade: 0,
    }; EquipSlot::COUNT];
    let mut count = 0;
    for (slot, item) in items.worn() {
        if let Some(entry) = buffer.get_mut(count) {
            *entry = EquippedItem {
                slot: slot.code(),
                item: item.vnum,
                rarity: item.rarity.get(),
                upgrade: u16::from(item.upgrade),
                unknown_4: 0,
                rune_upgrade: item
                    .lines
                    .as_deref()
                    .and_then(|lines| lines.runes.as_ref())
                    .map_or(0, |runes| runes.level),
            };
            count += 1;
        }
    }
    let worn = buffer.get(..count).unwrap_or_default();
    let packet = EquippedItems {
        main_weapon: marks(EquipSlot::MainWeapon),
        armor: marks(EquipSlot::Armor),
        items: (!worn.is_empty()).then_some(EquipmentList(Cow::Borrowed(worn))),
    };
    Answer::new(ctx, player).hold().send(&packet);
}
