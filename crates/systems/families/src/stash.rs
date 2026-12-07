//! The family warehouse (D164, `docs/spec/families/warehouse.md`): Salim's `n_run 1600` (open), `1601` (history),
//! `1602..1605` (the upgrades he sells), and the window's `f_deposit`, `f_withdraw`, `f_repos`, `f_stash_end`,
//! `fslog_cts`.
//!
//! The realm holds the warehouse and plans each action against it (`realm::families::plan`); the shard checks its own
//! side before it asks (the item put in), applies it when the realm reserved the action, and saves the player with
//! the warehouse's rows in one write ([`crate::reserved`]). Nothing reaches the mail: an item taken out needs room.

use crate::founding::{character, open_window, wall, window_npc};
use crate::members::{ask, open as open_lines};
use crate::messages::{self, info};
use crate::summary::{self, family};
use crate::{Reads, run_kind};
use content::{FamilyUpgradeKind, ItemFlag, View};
use game_api::items::ItemInstance;
use game_api::realm::families::{
    FamiliesRequest, FamilyRefusal, FamilyWindow, MAX_STACK, StashAction, StashItem, StashSlot, WAREHOUSE_PUT,
};
use game_api::stash::{item_of_text, item_text};
use game_api::{Ctx, NpcKey, NpcRunCall, PacketError, Player, PlayerKey};
use ids::{ItemInstanceId, ItemKind, ItemVnum, Pocket};
use packets::families::List;
use packets::families::requests::{StashDeposit, StashEnd, StashHistoryRequest, StashMove, StashWithdraw};
use packets::families::stash::{StashAll, StashEntry};

/// The window the warehouse keeps open (ours: never sent, no `wopen` has this code).
pub const STASH_WINDOW: u8 = 251;

/// The NPC of the open warehouse window, within reach.
fn at_window(ctx: &Ctx<'_>, player: PlayerKey) -> Option<NpcKey> {
    window_npc(ctx, player, STASH_WINDOW)
}

/// The warehouse's window at hand for an action (`f_deposit`, `f_withdraw`, `f_repos`): none while the player trades
/// (D166, `docs/spec/trade/exchange.md` §6: nothing moves in or out of the inventory during a trade; reference
/// server, the warehouse handlers refuse in an exchange).
fn acting_at_window(ctx: &Ctx<'_>, player: PlayerKey) -> Option<NpcKey> {
    if ctx.player(player).is_some_and(|p| p.trade().is_some()) {
        return None;
    }
    at_window(ctx, player)
}

/// `n_run 1600` at Salim: the warehouse (`f_stash_all`) for a member with the right to put items in, its family
/// with a warehouse (its warehouse upgrade: `[[upgrade]] warehouse`), not while trading.
///
/// Source: reference servers, the warehouse open (capacity above 0, the `Put` right, no trade; research 2 §1.10).
///
/// # Errors
/// [`PacketError::NotNow`] without a player.
pub fn open(ctx: &mut Ctx<'_>, player: PlayerKey, call: NpcRunCall) -> Result<(), PacketError> {
    debug_assert_eq!(call.kind, run_kind::STASH_OPEN);
    let character = character(ctx, player)?;
    let Some((capacity, right)) = family(ctx, player).map(|f| (f.stash, f.warehouse)) else {
        info(ctx, player, messages::refusal(&FamilyRefusal::NoFamily));
        return Ok(());
    };
    if ctx.player(player).is_some_and(|p| p.trade().is_some()) {
        return Err(PacketError::NotNow);
    }
    if capacity == 0 {
        info(ctx, player, messages::refusal(&FamilyRefusal::NoWarehouse));
        return Ok(());
    }
    if right < WAREHOUSE_PUT {
        info(ctx, player, messages::refusal(&FamilyRefusal::NotAllowed));
        return Ok(());
    }
    open_window(ctx, player, call.npc, STASH_WINDOW);
    ask(ctx, FamiliesRequest::StashOpen { character, capacity });
    Ok(())
}

/// `n_run 1601` at Salim: the warehouse history (`fslog_stc`), for a rank with the right to read it.
///
/// # Errors
/// [`PacketError::NotNow`] without a player.
pub fn history_at_npc(ctx: &mut Ctx<'_>, player: PlayerKey, _call: NpcRunCall) -> Result<(), PacketError> {
    open_lines(ctx, player, FamilyWindow::StashHistory)
}

/// `fslog_cts`: the warehouse history again.
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `fslog_cts`; [`PacketError::NotNow`] without a player.
pub fn history(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let _: StashHistoryRequest = game_api::decode(line)?;
    open_lines(ctx, player, FamilyWindow::StashHistory)
}

/// `f_stash_end`: the window is closed.
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `f_stash_end`.
pub fn end(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let _: StashEnd = game_api::decode(line)?;
    if at_window(ctx, player).is_some()
        && let Some(p) = ctx.player_mut(player)
    {
        p.close_window();
    }
    Ok(())
}

/// The upgrade an `n_run 1602..1605` button buys: the warehouse's first or second level, the members' first or second.
///
/// Source: the client's `npctalk.dat` (Salim's page 7: 21 slots, +28 slots, +20 members, +30 members).
#[must_use]
pub const fn upgrade_of(kind: u16) -> Option<(FamilyUpgradeKind, u8)> {
    match kind {
        run_kind::STASH_1 => Some((FamilyUpgradeKind::Warehouse, 1)),
        run_kind::STASH_2 => Some((FamilyUpgradeKind::Warehouse, 2)),
        run_kind::MEMBERS_1 => Some((FamilyUpgradeKind::Members, 1)),
        run_kind::MEMBERS_2 => Some((FamilyUpgradeKind::Members, 2)),
        _ => None,
    }
}

/// `n_run 1602..1605` at Salim: the head buys the upgrade the button names, from the items of Salim's shop (the
/// one whose `family_upgrade` has that kind and level), as the shop's window buys it.
///
/// Source: the client's `npctalk.dat` (Salim's buttons); ours (no reference handles them: they sell through the shop
/// only, research 2 §1.1).
///
/// # Errors
/// [`PacketError::NotNow`] for another kind, an NPC without such an item in its shop, or without a player.
pub fn upgrade(ctx: &mut Ctx<'_>, player: PlayerKey, call: NpcRunCall) -> Result<(), PacketError> {
    let (kind, level) = upgrade_of(call.kind).ok_or(PacketError::NotNow)?;
    let view = ctx.view::<Reads>();
    let spawn = call
        .npc
        .and_then(|npc| ctx.npc(npc))
        .and_then(game_api::Npc::spawn)
        .ok_or(PacketError::NotNow)?;
    let (_, shop) = view.shops().get(spawn).ok_or(PacketError::NotNow)?;
    let (vnum, row_price) = shop
        .items
        .iter()
        .map(|row| (row.item, row.price))
        .find(|&(item, _)| {
            view.item_attributes(item)
                .and_then(|a| a.family_upgrade)
                .is_some_and(|u| u.kind == kind && u.level == level)
        })
        .ok_or(PacketError::NotNow)?;
    buy(ctx, player, vnum, row_price);
    Ok(())
}

/// The head buys the upgrade `vnum` (its item's `family_upgrade`; the price its shop row's own, else the item's, as the
/// shop's window charges it: R1-9): checked here (the head, the gold, no answer held), then by the realm (owned, the
/// family's level, the upgrade before it), which reserves it; the gold is taken when the answer comes and saved with
/// the upgrade's row ([`crate::reserved`]).
///
/// Source: reference servers, the upgrade purchase (head only; the family's level; the upgrade before; the gold);
/// the NPC shop's price (`shop item price ?? item price`); D163 (the gold and the upgrade stored together).
pub fn buy(ctx: &mut Ctx<'_>, player: PlayerKey, vnum: ItemVnum, row_price: Option<u64>) {
    let view = ctx.view::<Reads>();
    let Some(attributes) = view.item_attributes(vnum) else {
        return;
    };
    let Some(upgrade) = attributes.family_upgrade else {
        return;
    };
    let price = row_price.unwrap_or(attributes.price);
    let Some(rank) = family(ctx, player).map(|f| f.rank) else {
        info(ctx, player, messages::refusal(&FamilyRefusal::NoFamily));
        return;
    };
    if rank != 0 {
        info(ctx, player, messages::refusal(&FamilyRefusal::NotAllowed));
        return;
    }
    if ctx.busy(player) {
        info(ctx, player, messages::BUSY);
        return;
    }
    if ctx.player(player).map_or(0, |p| p.progress().gold()) < price {
        info(ctx, player, messages::NO_GOLD);
        return;
    }
    let Ok(character) = character(ctx, player) else {
        return;
    };
    ask(
        ctx,
        FamiliesRequest::Buy {
            character,
            vnum: vnum.get(),
            price,
            min_level: upgrade.min_family_level,
            requires: upgrade.requires,
        },
    );
}

/// Whether `item` (of `stats_kind` and `attributes`) may go into the warehouse: tradable and sellable, not bound, not
/// a specialist card nor a quest item.
///
/// Source: reference servers, the warehouse deposit (refused: not tradable, not sellable, bound, specialist, quest
/// items; research 2 §1.10).
#[must_use]
pub fn storable(item: &ItemInstance, kind: ItemKind, flags: &[ItemFlag]) -> bool {
    item.bound.is_none()
        && !flags.contains(&ItemFlag::CannotTrade)
        && !flags.contains(&ItemFlag::CannotSell)
        && !matches!(kind, ItemKind::Specialist | ItemKind::Quest1 | ItemKind::Quest2)
}

/// Two numbers from the shard's item sequence for a warehouse action (a part split off, the transfer's reference).
fn fresh(ctx: &mut Ctx<'_>, vnum: ItemVnum) -> Option<[u64; 2]> {
    let a = ctx.new_item_id(vnum).ok()?;
    let b = ctx.new_item_id(vnum).ok()?;
    Some([a.get(), b.get()])
}

/// Asks the realm for a warehouse action (the window open at Salim, within reach; no answer held).
fn act(ctx: &mut Ctx<'_>, player: PlayerKey, action: StashAction, vnum: ItemVnum) -> Result<(), PacketError> {
    let character = character(ctx, player)?;
    let Some(capacity) = family(ctx, player).map(|f| f.stash) else {
        return Err(PacketError::NotNow);
    };
    let Some(fresh) = fresh(ctx, vnum) else {
        return Err(PacketError::NotNow);
    };
    let view = ctx.view::<Reads>();
    let limits = summary::limits(view, family(ctx, player));
    let wall = wall(ctx);
    ask(
        ctx,
        FamiliesRequest::Stash {
            character,
            action,
            capacity,
            fresh,
            limits,
            wall,
        },
    );
    Ok(())
}

/// `f_deposit <pocket> <slot> <amount> <to>`: `amount` (1 to 9,999, at most the stack) of the item at `slot` of
/// `pocket` (equipment, main or etc) into the warehouse's slot `to`; an item that may not go there is refused
/// ([`storable`]). Only a stack's part takes a new number here (split off when the action is stored).
///
/// Source: reference servers, the warehouse deposit (its checks; the amount 1..9999; the slot below the capacity;
/// equal stacks merged to 9999); D164 (the item leaves the inventory only with the warehouse's row, in one write).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `f_deposit`; [`PacketError::NotNow`] without the window open, in
/// a trade, a pocket that is not one of the three, an empty slot, an amount beyond the stack.
pub fn deposit(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: StashDeposit = game_api::decode(line)?;
    acting_at_window(ctx, player).ok_or(PacketError::NotNow)?;
    if ctx.busy(player) {
        info(ctx, player, messages::BUSY);
        return Ok(());
    }
    let pocket = Pocket::from_code(packet.pocket)
        .filter(|p| matches!(p, Pocket::Equipment | Pocket::Main | Pocket::Etc))
        .ok_or(PacketError::NotNow)?;
    let view = ctx.view::<Reads>();
    let p = ctx.player(player).ok_or(PacketError::NotNow)?;
    let held = p
        .items()
        .get(game_api::items::ItemPlace::Pocket(pocket, packet.slot))
        .ok_or(PacketError::NotNow)?;
    if packet.amount == 0 || packet.amount > held.amount || packet.amount > MAX_STACK {
        return Err(PacketError::NotNow);
    }
    let kind = view.item(held.vnum).map(|stats| stats.kind);
    let flags = view.item_attributes(held.vnum).map(|a| &*a.flags);
    let (Some(kind), Some(flags)) = (kind, flags) else {
        return Err(PacketError::NotNow);
    };
    if !storable(held, kind, flags) {
        info(ctx, player, messages::NOT_STORABLE);
        return Ok(());
    }
    let mut item = held.clone();
    let whole = packet.amount == held.amount;
    if !whole {
        item.id = ctx.new_item_id(item.vnum).map_err(|_| PacketError::NotNow)?;
        item.amount = packet.amount;
    }
    let source = ctx
        .player(player)
        .and_then(|p| p.items().get(game_api::items::ItemPlace::Pocket(pocket, packet.slot)))
        .map(|held| held.id)
        .ok_or(PacketError::NotNow)?;
    let vnum = item.vnum;
    let action = StashAction::Deposit {
        item: stash_item(&item, pocket),
        slot: packet.to,
        pocket: pocket.code(),
        from: packet.slot,
        source,
    };
    act(ctx, player, action, vnum)
}

/// The warehouse's form of `item` (whole, as it will be there) from `pocket`.
#[must_use]
pub fn stash_item(item: &ItemInstance, pocket: Pocket) -> StashItem {
    StashItem {
        id: item.id,
        vnum: item.vnum.get(),
        amount: item.amount,
        // An item with lines never stacks (`ItemInstance::stacks_with`): the realm merges only what is marked so.
        stacks: matches!(pocket, Pocket::Main | Pocket::Etc) && item.lines.is_none(),
        reference: 0,
        data: item_text(item),
    }
}

/// `f_withdraw <slot> <amount>`: `amount` of the item in `slot`, for a rank with the right to withdraw. The room is
/// checked when the realm reserved it: a free slot of the item's pocket for the amount asked (never the mail).
///
/// Source: reference servers, the warehouse withdrawal (the `PutAndWithdraw` right); D164 (room for the amount asked,
/// not the whole stack; nothing overflows to the mail).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `f_withdraw`; [`PacketError::NotNow`] without the window open, in a trade.
pub fn withdraw(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: StashWithdraw = game_api::decode(line)?;
    acting_at_window(ctx, player).ok_or(PacketError::NotNow)?;
    if ctx.busy(player) {
        info(ctx, player, messages::BUSY);
        return Ok(());
    }
    let action = StashAction::Withdraw {
        slot: packet.slot,
        amount: packet.amount,
    };
    act(ctx, player, action, ItemVnum::new(0))
}

/// `f_repos <from> <amount> <to>`: moves, splits, merges or swaps inside the warehouse.
///
/// Source: reference servers, the warehouse move (into an empty slot: moved or split; onto another item: swapped;
/// onto an equal stack: merged to 9999).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `f_repos`; [`PacketError::NotNow`] without the window open, in a trade.
pub fn reposition(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: StashMove = game_api::decode(line)?;
    acting_at_window(ctx, player).ok_or(PacketError::NotNow)?;
    if ctx.busy(player) {
        info(ctx, player, messages::BUSY);
        return Ok(());
    }
    let action = StashAction::Move {
        from: packet.from,
        amount: packet.amount,
        to: packet.to,
    };
    act(ctx, player, action, ItemVnum::new(0))
}

/// A slot as the window draws it: equipment `<amount>.<rarity>.<upgrade>.<runes>`, a specialist card
/// `<upgrade>.0.0`, anything else `<amount>.0.0.0`; an empty slot `<slot>.-1.0.0.0`.
///
/// Source: reference servers, the warehouse item packets (research 2 §1.4).
#[must_use]
pub fn entry(view: View<'_, Reads>, slot: &StashSlot) -> StashEntry {
    let Some(item) = &slot.item else {
        return StashEntry::empty(slot.slot);
    };
    let vnum = ItemVnum::new(item.vnum);
    let pocket = view
        .item_attributes(vnum)
        .map_or(Pocket::Main, |attributes| attributes.pocket);
    let instance = item_of_text(&item.data);
    let rarity = instance.as_ref().map_or(0, |i| i64::from(i.rarity.get()));
    let upgrade = instance.as_ref().map_or(0, |i| i64::from(i.upgrade));
    let runes = instance
        .as_ref()
        .and_then(|i| i.lines.as_ref())
        .and_then(|lines| lines.runes.as_ref())
        .map_or(0, |runes| i64::try_from(runes.lines.len()).unwrap_or(0));
    let values = match pocket {
        Pocket::Equipment => vec![i64::from(item.amount), rarity, upgrade, runes],
        Pocket::Specialist => vec![upgrade, 0, 0],
        _ => vec![i64::from(item.amount), 0, 0, 0],
    };
    StashEntry {
        slot: slot.slot,
        vnum: i64::from(item.vnum),
        pocket: pocket.code(),
        values,
    }
}

/// `f_stash_all <capacity> <items>`.
pub fn send_all(ctx: &mut Ctx<'_>, player: PlayerKey, capacity: u16, items: &[StashSlot]) {
    let view = ctx.view::<Reads>();
    let entries: Vec<StashEntry> = items.iter().map(|slot| entry(view, slot)).collect();
    ctx.send(
        player,
        &StashAll {
            capacity,
            items: (!entries.is_empty()).then_some(List(entries)),
        },
    );
}

/// The item a warehouse slot holds as the inventory will hold it (`None` when its text does not read).
#[must_use]
pub fn instance(item: &StashItem) -> Option<ItemInstance> {
    let mut instance = item_of_text(&item.data)?;
    instance.id = ItemInstanceId::new(item.id.get());
    instance.amount = item.amount;
    Some(instance)
}

/// Whether `player` may hold one more item in a free slot of `pocket`.
#[must_use]
pub fn has_room(player: &Player, pocket: Pocket) -> bool {
    player.items().first_free(pocket).is_some()
}
