//! Where an item from the bazaar lands (a purchase, a claim's rest): onto an equal stack with room for all of it, else
//! into the first free slot of its pocket, whichever comes first in slot order (`Inventory::add`, as a pickup or a
//! trade does; review R1-9). Its number is merged away on a stack: it arrives (`created` or `received`, the bazaar's
//! lineage), is `destroyed` into the stack at once, and the stack is `changed` with its new amount, so both audits
//! follow it.

use crate::Reads;
use game_api::items::{Added, ItemEvent, ItemEventKind, ItemInstance, ItemPlace};
use game_api::{Ctx, PlayerKey};
use ids::{ItemVnum, Pocket};

/// The pocket of an item and how many one slot of it holds (the equipment pocket's never stack).
fn pocket_of(ctx: &Ctx<'_>, vnum: ItemVnum) -> Option<(Pocket, u16)> {
    let attributes = ctx.view::<Reads>().item_attributes(vnum)?;
    let stack = if attributes.pocket == Pocket::Equipment {
        1
    } else {
        attributes.stack.max(1)
    };
    Some((attributes.pocket, stack))
}

/// Whether `amount` of `vnum` may land in the player's inventory: a free slot of its pocket, or a stack of the item
/// with room for all of it. Asked before the item's values are known (a purchase before the realm reserved it): the
/// reserved handler places the item itself, and refuses then when no equal stack takes it.
#[must_use]
pub fn has_room(ctx: &Ctx<'_>, player: PlayerKey, vnum: ItemVnum, amount: u16) -> bool {
    let (Some((pocket, stack)), Some(p)) = (pocket_of(ctx, vnum), ctx.player(player)) else {
        return false;
    };
    let items = p.items();
    items.first_free(pocket).is_some()
        || items
            .pocket(pocket)
            .any(|(_, held)| held.vnum == vnum && u32::from(held.amount) + u32::from(amount) <= u32::from(stack))
}

/// Puts `item` into the player's inventory and logs `arrival` (its `created` or `received`); on an equal stack, the
/// item is then `destroyed` into it and the stack `changed`. Its place, `None` when it fits nowhere (nothing changed
/// then).
pub fn take_in(ctx: &mut Ctx<'_>, player: PlayerKey, item: ItemInstance, arrival: ItemEvent) -> Option<ItemPlace> {
    let (pocket, stack) = pocket_of(ctx, item.vnum)?;
    let (id, vnum, amount) = (item.id, item.vnum, item.amount);
    let (at, source) = (arrival.at, arrival.source.clone());
    let items = ctx.player_mut(player)?.items_mut();
    let added = if amount <= stack {
        items.add(item, pocket, stack).ok()?
    } else {
        // More than one slot holds (a listing of a smaller stack's item): a slot of its own, as it was listed.
        let place = ItemPlace::Pocket(pocket, items.first_free(pocket)?);
        items.insert(place, item).ok()?;
        Added::New { place }
    };
    items.log(arrival);
    let place = match added {
        Added::New { place } => place,
        Added::Stacked { place, item: into } => {
            let held = items.get(place).map_or(amount, |held| held.amount);
            items.log(ItemEvent {
                at,
                kind: ItemEventKind::Destroyed,
                item: Some(id),
                vnum,
                amount,
                source: source.clone(),
                detail: Some(format!(r#"{{"merged_into":{}}}"#, into.get()).into()),
            });
            items.log(ItemEvent {
                at,
                kind: ItemEventKind::Changed,
                item: Some(into),
                vnum,
                amount: held,
                source,
                detail: Some(format!(r#"{{"merged":{},"added":{amount},"amount":{held}}}"#, id.get()).into()),
            });
            place
        }
    };
    Some(place)
}
