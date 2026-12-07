//! The item changes of the shops and crafting: room, making an item, taking materials, each logged with its source
//! (`docs/spec/items/instances.md` §5) and its slot told to the inventory (`Event::PocketSlotChanged`).

use crate::Reads;
use content::{Lang, View};
use game_api::items::{Added, ItemEvent, ItemEventKind, ItemInstance, ItemPlace};
use game_api::{Ctx, Event, Player, PlayerKey};
use ids::{ItemVnum, Pocket, TextKey, TextTable};
use packets::rewards::Gold;

/// Where `item` lands in `pocket` as [`game_api::items::Inventory::add`] puts it, in slot order: onto an equal stack
/// with room for all of it (`Some(false)`), or into a free slot as a new item (`Some(true)`); `None` when it does not
/// fit. Only a new item needs a number of its own.
#[must_use]
pub fn lands_new(player: &Player, item: &ItemInstance, pocket: Pocket, stack: u16) -> Option<bool> {
    lands_new_after(player, item, (pocket, stack), &[])
}

/// [`lands_new`] on the inventory as it will be once `taken` (item, pocket, amount) is taken as [`take`] takes it,
/// stack by stack in slot order: a slot a material empties is free for the item (council P7A N2: a crafted result
/// decided before its materials were taken landed, as a new item without a number, in a slot they freed).
#[must_use]
pub fn lands_new_after(
    player: &Player,
    item: &ItemInstance,
    (pocket, stack): (Pocket, u16),
    taken: &[(ItemVnum, Pocket, u16)],
) -> Option<bool> {
    // What each slot holds once the materials are taken (0: free), on the stack.
    let mut left = [0u16; game_api::items::POCKET_SLOTS as usize];
    for (slot, held) in player.items().pocket(pocket) {
        if let Some(amount) = left.get_mut(usize::from(slot)) {
            *amount = held.amount;
        }
    }
    for &(vnum, from, amount) in taken {
        if from != pocket {
            continue;
        }
        let mut amount = amount;
        for (slot, held) in player.items().pocket(pocket) {
            if amount == 0 {
                break;
            }
            if held.vnum != vnum {
                continue;
            }
            if let Some(have) = left.get_mut(usize::from(slot)) {
                let part = (*have).min(amount);
                *have -= part;
                amount -= part;
            }
        }
    }
    let held = |slot: u8| player.items().get(ItemPlace::Pocket(pocket, slot));
    for (slot, &amount) in (0u8..).zip(left.iter()) {
        if amount == 0 {
            return Some(true);
        }
        if held(slot).is_some_and(|held| held.stacks_with(item))
            && u32::from(amount) + u32::from(item.amount) <= u32::from(stack)
        {
            return Some(false);
        }
    }
    None
}

/// Adds `item` to `pocket` and logs it with `source`: `created` (with `detail`) for a new slot, `changed` for an
/// equal stack; the slot is told to the inventory. An item that lands in a slot of its own without a number gets one
/// here (the callers take it before anything changes; this is the guard). Its place, `None` when it does not fit or no
/// number is left (the caller checked [`lands_new`] first: nothing changed then).
pub fn give(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    item: ItemInstance,
    (pocket, stack): (Pocket, u16),
    source: &str,
    detail: String,
) -> Option<ItemPlace> {
    let mut item = item;
    // A new slot always holds a numbered item: never number 0 (`CHECK (id > 0)` would refuse every later save).
    if item.id.get() == 0 && ctx.player(player).and_then(|p| lands_new(p, &item, pocket, stack)) == Some(true) {
        item.id = ctx.new_item_id(item.vnum).ok()?;
    }
    let (id, vnum, amount) = (item.id, item.vnum, item.amount);
    let now = ctx.now();
    let items = ctx.player_mut(player)?.items_mut();
    let added = items.add(item, pocket, stack).ok()?;
    let (place, event) = match added {
        Added::New { place } => (
            place,
            ItemEvent {
                at: now,
                kind: ItemEventKind::Created,
                item: Some(id),
                vnum,
                amount,
                source: source.into(),
                detail: Some(detail.into()),
            },
        ),
        Added::Stacked { place, item } => {
            let held = items.get(place).map_or(amount, |held| held.amount);
            (
                place,
                ItemEvent {
                    at: now,
                    kind: ItemEventKind::Changed,
                    item: Some(item),
                    vnum,
                    amount,
                    source: source.into(),
                    detail: Some(format!("{{\"added\":{amount},\"amount\":{held}}}").into()),
                },
            )
        }
    };
    items.log(event);
    slot_changed(ctx, player, place);
    Some(place)
}

/// How many of `vnum` the player holds in `pocket`.
#[must_use]
pub fn held(player: &Player, vnum: ItemVnum, pocket: Pocket) -> u32 {
    player
        .items()
        .pocket(pocket)
        .filter(|(_, item)| item.vnum == vnum)
        .map(|(_, item)| u32::from(item.amount))
        .sum()
}

/// Takes `amount` of `vnum` from `pocket`, stack by stack in slot order: a stack emptied is `destroyed`, one left with
/// some `changed`, each logged with `source` and told to the inventory. Whether all of it was there (the caller
/// checked [`held`] first: nothing is taken otherwise).
pub fn take(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    (vnum, pocket): (ItemVnum, Pocket),
    amount: u16,
    source: &str,
) -> bool {
    let Some(p) = ctx.player(player) else {
        return false;
    };
    if held(p, vnum, pocket) < u32::from(amount) {
        return false;
    }
    let mut left = amount;
    while left > 0 {
        let now = ctx.now();
        let Some(items) = ctx.player_mut(player).map(Player::items_mut) else {
            return false;
        };
        let Some((slot, have)) = items
            .pocket(pocket)
            .find(|(_, item)| item.vnum == vnum)
            .map(|(slot, item)| (slot, item.amount))
        else {
            return false;
        };
        let place = ItemPlace::Pocket(pocket, slot);
        let part = have.min(left);
        let event = if part == have {
            let Some(item) = items.remove(place) else {
                return false;
            };
            ItemEvent {
                at: now,
                kind: ItemEventKind::Destroyed,
                item: Some(item.id),
                vnum,
                amount: part,
                source: source.into(),
                detail: None,
            }
        } else {
            let Some(item) = items.get_mut(place) else {
                return false;
            };
            item.amount -= part;
            let (id, after) = (item.id, item.amount);
            ItemEvent {
                at: now,
                kind: ItemEventKind::Changed,
                item: Some(id),
                vnum,
                amount: after,
                source: source.into(),
                detail: Some(format!("{{\"amount\":[{have},{after}]}}").into()),
            }
        };
        items.log(event);
        slot_changed(ctx, player, place);
        left -= part;
    }
    true
}

/// Tells the inventory that a pocket slot changed (`ivn` follows).
pub fn slot_changed(ctx: &mut Ctx<'_>, player: PlayerKey, place: ItemPlace) {
    if let ItemPlace::Pocket(pocket, slot) = place {
        ctx.emit(Event::PocketSlotChanged { player, pocket, slot });
    }
}

/// An item's name, as the client's English texts have it (empty when they lack it).
#[must_use]
pub fn name(view: View<'_, Reads>, vnum: ItemVnum) -> &str {
    view.item_attributes(vnum)
        .and_then(|attributes| view.text(Lang::Uk, TextKey::new(TextTable::Item, attributes.name)))
        .unwrap_or("")
}

/// `gold`: the gold the player carries now.
pub fn send_gold(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(gold) = ctx.player(player).map(|p| p.progress().gold()) else {
        return;
    };
    ctx.send(player, &Gold { gold, bank: 0 });
}
