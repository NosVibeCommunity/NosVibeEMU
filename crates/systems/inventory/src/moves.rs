//! Moving items between slots: `mvi` within a pocket, `mve` between the equipment, specialist and costume pockets
//! (`docs/spec/items/inventory.md` §2).

use crate::{Reads, listing};
use content::ItemAttributes;
use game_api::items::{ItemEvent, ItemEventKind, ItemPlace, POCKET_SLOTS};
use game_api::{Ctx, PacketError, PlayerKey};
use ids::{ItemKind, Pocket};
use packets::items::{MoveBetweenPockets, MoveItem};

/// Whether items of `pocket` stack: the main and etc pockets. Source: reference server, its stackable check (the
/// equipment, specialist, costume and miniland pockets do not stack).
#[must_use]
pub const fn stacks_in(pocket: Pocket) -> bool {
    matches!(pocket, Pocket::Main | Pocket::Etc)
}

/// What `mvi` does with `amount` of the item of `from`, by what `to` holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Plan {
    /// To a free slot, all of it.
    Move,
    /// To a free slot, part of it: a new item.
    Split,
    /// Onto an equal stack, as much as fits (`stack`: the definition's stack size).
    Merge {
        /// How many one slot holds.
        stack: u16,
    },
    /// The two items change places.
    Swap,
}

/// Decides what `mvi` does: `held` is how many the item of `from` holds; `onto` the item of `to` if any, with
/// whether it is the same item (same definition, and the two may share a stack) and the definition's stack size.
///
/// Source: reference server, its item move: to a free slot all of it moves, part of it splits off; onto the same item
/// in a stacking pocket it fills that stack; onto any other item the two change places.
#[must_use]
pub fn plan(pocket: Pocket, amount: u16, held: u16, onto: Option<(bool, Option<u16>)>) -> Plan {
    match onto {
        None if amount < held => Plan::Split,
        None => Plan::Move,
        Some((true, Some(stack))) if stacks_in(pocket) => Plan::Merge { stack },
        Some(_) => Plan::Swap,
    }
}

/// `mvi <pocket> <slot> <amount> <to>`: moves `amount` of the item of `slot` to `to` in the same pocket
/// ([`plan`]). The client gets the `ivn` of the slot moved from, then of the slot moved to; a swap writes the slot
/// moved to first (the reference server's order). A split's new item is numbered from the shard's block
/// (`created`, source `client mvi`); a stack merged away entirely is `destroyed`.
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `mvi`; [`PacketError::NotNow`] for an amount of 0, the same
/// slot, the miniland pocket or a code no pocket has, a slot beyond the pocket, an empty slot, more than the item
/// holds, a split of an item with lines or without a new number, a stack already full.
pub fn move_item(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: MoveItem = game_api::decode(line)?;
    if crate::messages::trading(ctx, player) || crate::messages::busy(ctx, player) {
        return Err(PacketError::NotNow);
    }
    let pocket = Pocket::from_code(packet.pocket).ok_or(PacketError::NotNow)?;
    let slot = u8::try_from(packet.slot).map_err(|_| PacketError::NotNow)?;
    if packet.amount == 0 || slot == packet.to || pocket == Pocket::Miniland || packet.to >= POCKET_SLOTS {
        return Err(PacketError::NotNow);
    }
    let (from, to) = (ItemPlace::Pocket(pocket, slot), ItemPlace::Pocket(pocket, packet.to));
    let view = ctx.view::<Reads>();
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    let item = p.items().get(from).ok_or(PacketError::NotNow)?;
    if packet.amount > item.amount {
        return Err(PacketError::NotNow);
    }
    let onto = p.items().get(to).map(|other| {
        let same = other.stacks_with(item);
        (
            same,
            view.item_attributes(item.vnum)
                .map(|attributes: &ItemAttributes| attributes.stack),
        )
    });
    let (id, vnum) = (item.id, item.vnum);
    let decided = plan(pocket, packet.amount, item.amount, onto);
    let now = ctx.now();
    match decided {
        Plan::Move | Plan::Swap => {
            let items = ctx.player_mut(player).ok_or(PacketError::NotNow)?.items_mut();
            items.move_item(from, to).map_err(|_| PacketError::NotNow)?;
            if decided == Plan::Swap {
                listing::send_slot(ctx, player, to);
                listing::send_slot(ctx, player, from);
            } else {
                listing::send_slot(ctx, player, from);
                listing::send_slot(ctx, player, to);
            }
        }
        Plan::Split => {
            let new = ctx.new_item_id(vnum).map_err(|_| PacketError::NotNow)?;
            let items = ctx.player_mut(player).ok_or(PacketError::NotNow)?.items_mut();
            items
                .split(from, to, packet.amount, new)
                .map_err(|_| PacketError::NotNow)?;
            items.log(ItemEvent {
                at: now,
                kind: ItemEventKind::Created,
                item: Some(new),
                vnum,
                amount: packet.amount,
                source: "client mvi".into(),
                detail: Some(format!("{{\"split_from\":{}}}", id.get()).into()),
            });
            listing::send_slot(ctx, player, from);
            listing::send_slot(ctx, player, to);
        }
        Plan::Merge { stack } => {
            let items = ctx.player_mut(player).ok_or(PacketError::NotNow)?.items_mut();
            let merged = items
                .merge(from, to, packet.amount, stack)
                .map_err(|_| PacketError::NotNow)?;
            if merged.emptied {
                let into = items.get(to).map_or(0, |stack| stack.id.get());
                items.log(ItemEvent {
                    at: now,
                    kind: ItemEventKind::Destroyed,
                    item: Some(id),
                    vnum,
                    amount: merged.moved,
                    source: "client mvi".into(),
                    detail: Some(format!("{{\"merged_into\":{into}}}").into()),
                });
            }
            listing::send_slot(ctx, player, from);
            listing::send_slot(ctx, player, to);
        }
    }
    Ok(())
}

/// Whether an item of `kind` may lie in `pocket` by `mve`: specialist cards in the equipment and specialist pockets,
/// fashion in the equipment and costume pockets.
///
/// Source: reference server, `mve` handler (only specialist cards and fashion move between these pockets); ours: each
/// goes only to its own special pocket (the reference server does not check which, and would put a hat among the
/// specialist cards).
#[must_use]
pub const fn may_lie_in(kind: ItemKind, pocket: Pocket) -> bool {
    matches!(
        (kind, pocket),
        (ItemKind::Specialist, Pocket::Equipment | Pocket::Specialist)
            | (ItemKind::Fashion, Pocket::Equipment | Pocket::Costume)
    )
}

/// `mve <pocket> <slot> <to pocket> <to>`: moves the item of `slot` to `to` of another of the equipment, specialist
/// and costume pockets ([`may_lie_in`]); onto an item, the two change places when each may lie in the other's
/// pocket. The client gets the `ivn` of the slot moved from, then of the slot moved to.
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `mve`; [`PacketError::NotNow`] for the same place, a pocket that
/// is not one of the three, a slot beyond the pocket, an empty slot, an inert item, an item the pocket moved to does
/// not take, a swap with an item the first pocket does not take.
pub fn move_between_pockets(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: MoveBetweenPockets = game_api::decode(line)?;
    if crate::messages::trading(ctx, player) || crate::messages::busy(ctx, player) {
        return Err(PacketError::NotNow);
    }
    let special = |code| {
        Pocket::from_code(code)
            .filter(|pocket| matches!(pocket, Pocket::Equipment | Pocket::Specialist | Pocket::Costume))
    };
    let (pocket, to_pocket) = special(packet.pocket)
        .zip(special(packet.to_pocket))
        .ok_or(PacketError::NotNow)?;
    let slot = u8::try_from(packet.slot).map_err(|_| PacketError::NotNow)?;
    let to = u8::try_from(packet.to)
        .ok()
        .filter(|&to| to < POCKET_SLOTS)
        .ok_or(PacketError::NotNow)?;
    let (from, to) = (ItemPlace::Pocket(pocket, slot), ItemPlace::Pocket(to_pocket, to));
    if from == to {
        return Err(PacketError::NotNow);
    }
    let view = ctx.view::<Reads>();
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    let kind_of = |place| {
        p.items()
            .get(place)
            .and_then(|item| view.item(item.vnum))
            .map(|stats| stats.kind)
    };
    let kind = kind_of(from).ok_or(PacketError::NotNow)?;
    if !may_lie_in(kind, to_pocket) {
        return Err(PacketError::NotNow);
    }
    if p.items().get(to).is_some() && !kind_of(to).is_some_and(|other| may_lie_in(other, pocket)) {
        return Err(PacketError::NotNow);
    }
    let items = ctx.player_mut(player).ok_or(PacketError::NotNow)?.items_mut();
    items.move_item(from, to).map_err(|_| PacketError::NotNow)?;
    listing::send_slot(ctx, player, from);
    listing::send_slot(ctx, player, to);
    Ok(())
}
