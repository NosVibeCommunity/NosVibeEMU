//! The confirmations and the transfer (`docs/spec/trade/exchange.md` §4, §5): every check of both sides is made on
//! copies of their inventories before anything changes; then both sides change in one step, both answers are held,
//! and one joint save stores both (D155, D156).

use crate::rules::{GoldProblem, Unlistable, listable, net_gold};
use crate::texts::{self, MAX_GOLD, NO_ROOM, NOT_ENOUGH_GOLD, NOT_TRADABLE, WAITING};
use crate::{Reads, close};
use content::{ItemFlag, View};
use game_api::items::{Added, Inventory, ItemEvent, ItemEventKind, ItemInstance, ItemPlace};
use game_api::{Ctx, Event, GameTime, PlayerKey, TradeSide};
use ids::{CharacterId, ItemInstanceId, ItemVnum, Pocket};
use packets::rewards::Gold;
use packets::trade::{ExchangeClose, ExchangeOutcome, MAX_OFFERED};

/// `req_exc 3`: a confirmation. Ignored outside a trade and until **both** sides registered their offers. The first
/// confirmation of the two is noted and its side told it waits for the other; the second runs [`complete`]. A side
/// whose partner no longer trades with it ends its trade.
///
/// Source: reference server, the exchange request handler (confirmed: ignored until both registered; the first
/// `AcceptedTrade` answers `TRADE_INFO_WAITING_FOR_TARGET`; the second transfers).
pub fn confirm(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some((me, side)) = ctx.player(player).and_then(|p| Some((p.character(), p.trade()?))) else {
        return;
    };
    let registered = side.registered;
    let partner = side
        .partner
        .and_then(|partner| ctx.world().player_by_character(partner))
        .filter(|&partner| ctx.player(partner).and_then(|p| p.trade()).and_then(|t| t.partner) == Some(me));
    let Some(partner) = partner else {
        close::close(ctx, player);
        return;
    };
    let Some(other) = ctx.player(partner).and_then(|p| p.trade()) else {
        return;
    };
    if !registered || !other.registered {
        return;
    }
    let other_confirmed = other.confirmed;
    if let Some(p) = ctx.player_mut(player) {
        p.trade_mut().confirmed = true;
    }
    if !other_confirmed {
        let name = ctx.player(partner).map(|p| p.name.clone()).unwrap_or_default();
        texts::info(ctx, player, &texts::with(WAITING, &[&name]));
        return;
    }
    complete(ctx, player, partner);
}

/// One side of the transfer while it is planned: its player, its offer, a copy of its inventory changed as the
/// transfer would change it, the items it gives (taken out of the copy) and the slots that changed.
struct Side {
    player: PlayerKey,
    character: CharacterId,
    offer: TradeSide,
    items: Inventory,
    gives: Vec<ItemInstance>,
    changed: Vec<(Pocket, u8)>,
    gold: u64,
}

/// Why a transfer is refused, and to whom what is said; the trade closes.
#[derive(Clone, Copy, Debug)]
enum Refused {
    /// Nothing is said.
    Silent,
    /// `msg 0 <text>` to one side.
    One(PlayerKey, &'static str),
    /// `msg 0 <text>` to both.
    Both(&'static str),
}

/// The transfer, after both confirmed. Every check comes before any change, on copies, so a refusal changes nothing:
///
/// 1. neither side waits for a durable answer (D141);
/// 2. each listed item is still at its place, the same item (its number), with at least the amount listed, and still
///    tradable under the content of now (a reload may have made it untradable);
/// 3. each side carries the gold it offered, and ends with no more than `[economy] max_gold` (its net gold: what it
///    carries, less what it gives, plus what it receives);
/// 4. a number for the transfer and one for each part of a stack given (split first: the part given is a new item,
///    `created`, then sent whole);
/// 5. both sides' gifts taken out of the copies first (the slots they free count), then each side's received items
///    put into its copy as the inventory adds an item (onto an equal stack with room for all of it, else the first
///    free slot of its pocket): a side without room refuses the trade (never anything sent elsewhere).
///
/// Then both copies replace the inventories, both trades end, the gold moves (one gold event per side, its net
/// change), both answers are held (`exc_close 1`, `gold`, the changed slots' `ivn`), and one joint save stores both.
///
/// Source: reference server, the transfer handler (the gold limit, `INFORMATION_MESSAGE_MAX_GOLD` to both;
/// `INTERACTION_MESSAGE_NOT_ENOUGH_PLACE` to the side without room; `exc_close 1` to both). Ours, fixing its defects
/// (research A4): the exact net space and gold checks, the checks before any change, item numbers kept, one
/// transaction for both (plan D155, D156).
pub fn complete(ctx: &mut Ctx<'_>, a: PlayerKey, b: PlayerKey) {
    match plan(ctx, a, b) {
        Ok((first, second, reference)) => apply(ctx, first, second, reference),
        Err(why) => {
            close::close(ctx, a);
            match why {
                Refused::Silent => {}
                Refused::One(player, text) => texts::shout(ctx, player, text),
                Refused::Both(text) => {
                    texts::shout(ctx, a, text);
                    texts::shout(ctx, b, text);
                }
            }
        }
    }
}

/// Plans the transfer (the checks of [`complete`]); both sides as they will be, and the transfer's number.
fn plan(ctx: &mut Ctx<'_>, a: PlayerKey, b: PlayerKey) -> Result<(Side, Side, u64), Refused> {
    if ctx.busy(a) || ctx.busy(b) {
        return Err(Refused::Silent);
    }
    let view = ctx.view::<Reads>();
    let limit = view.world().economy().max_gold;
    let mut first = side_of(ctx, a)?;
    let mut second = side_of(ctx, b)?;
    for side in [&first, &second] {
        listed_still(view, side)?;
    }
    let end = |side: &Side, other: &Side| match net_gold(side.gold, side.offer.gold, other.offer.gold, limit) {
        Ok(_) => Ok(()),
        Err(GoldProblem::NotEnough) => Err(Refused::One(side.player, NOT_ENOUGH_GOLD)),
        Err(GoldProblem::AboveLimit) => Err(Refused::Both(MAX_GOLD)),
    };
    end(&first, &second)?;
    end(&second, &first)?;
    // The transfer's number: a fresh item number, never given twice across the shards (D66), so an item that comes
    // back pairs each `sent` with its own `received` (`audit.md` §3). Not an item: no definition can block it.
    let reference = ctx.new_item_id(ItemVnum::new(0)).map_err(|_| Refused::Silent)?.get();
    let now = ctx.now();
    let parts_a = split_numbers(ctx, &first)?;
    let parts_b = split_numbers(ctx, &second)?;
    take(&mut first, &parts_a, second.character, reference, now);
    take(&mut second, &parts_b, first.character, reference, now);
    let (gives_a, gives_b) = (std::mem::take(&mut first.gives), std::mem::take(&mut second.gives));
    receive(view, &mut second, gives_a, first.character, reference, now)?;
    receive(view, &mut first, gives_b, second.character, reference, now)?;
    Ok((first, second, reference))
}

/// A side as it stands: its offer, a copy of its inventory, its gold.
fn side_of(ctx: &Ctx<'_>, player: PlayerKey) -> Result<Side, Refused> {
    let p = ctx.player(player).ok_or(Refused::Silent)?;
    let offer = p.trade().ok_or(Refused::Silent)?.clone();
    Ok(Side {
        player,
        character: p.character(),
        offer,
        items: p.items().clone(),
        gives: Vec::new(),
        changed: Vec::new(),
        gold: p.progress().gold(),
    })
}

/// Whether every item `side` listed is still the item listed, with at least the amount listed, and tradable now.
fn listed_still(view: View<'_, Reads>, side: &Side) -> Result<(), Refused> {
    for listed in &side.offer.items {
        let item = side
            .items
            .get(ItemPlace::Pocket(listed.pocket, listed.slot))
            .filter(|item| item.id == listed.item);
        let cannot = item
            .and_then(|item| view.item_attributes(item.vnum))
            .map(|attributes| attributes.flags.contains(&ItemFlag::CannotTrade));
        match listable(item, cannot, listed.amount) {
            Ok(()) => {}
            Err(Unlistable::NotTradable) => return Err(Refused::One(side.player, NOT_TRADABLE)),
            Err(Unlistable::NoItem | Unlistable::Amount) => return Err(Refused::Silent),
        }
    }
    Ok(())
}

/// A new item number for each part of a stack `side` gives (in its offer's order; `None` for an item given whole).
fn split_numbers(ctx: &mut Ctx<'_>, side: &Side) -> Result<[Option<ItemInstanceId>; MAX_OFFERED], Refused> {
    let mut parts = [None; MAX_OFFERED];
    for (listed, part) in side.offer.items.iter().zip(parts.iter_mut()) {
        let Some(item) = side.items.get(ItemPlace::Pocket(listed.pocket, listed.slot)) else {
            return Err(Refused::Silent);
        };
        if listed.amount < item.amount {
            *part = Some(ctx.new_item_id(item.vnum).map_err(|_| Refused::Silent)?);
        }
    }
    Ok(parts)
}

/// Takes what `side` gives out of its copy, logging each item `sent` to `to` (a part of a stack: its new number
/// `created` first, split from the stack).
fn take(side: &mut Side, parts: &[Option<ItemInstanceId>; MAX_OFFERED], to: CharacterId, reference: u64, at: GameTime) {
    let source: Box<str> = format!("trade {reference}").into();
    for (listed, part) in side.offer.items.iter().zip(parts) {
        let place = ItemPlace::Pocket(listed.pocket, listed.slot);
        let given = match part {
            Some(number) => {
                let Some(stack) = side.items.get_mut(place) else {
                    continue;
                };
                stack.amount -= listed.amount;
                let mut given = stack.clone();
                given.id = *number;
                given.amount = listed.amount;
                side.items.mark_changed();
                side.items.log(ItemEvent {
                    at,
                    kind: ItemEventKind::Created,
                    item: Some(given.id),
                    vnum: given.vnum,
                    amount: given.amount,
                    source: source.clone(),
                    detail: Some(
                        format!(
                            r#"{{"split_from":{},"rarity":{},"upgrade":{}}}"#,
                            listed.item.get(),
                            given.rarity.get(),
                            given.upgrade
                        )
                        .into(),
                    ),
                });
                given
            }
            None => {
                let Some(given) = side.items.remove(place) else {
                    continue;
                };
                given
            }
        };
        side.items.log(ItemEvent {
            at,
            kind: ItemEventKind::Sent,
            item: Some(given.id),
            vnum: given.vnum,
            amount: given.amount,
            source: source.clone(),
            detail: Some(format!(r#"{{"to":{},"ref":{reference}}}"#, to.get()).into()),
        });
        side.changed.push((listed.pocket, listed.slot));
        side.gives.push(given);
    }
}

/// Puts `items` (given by `from`) into `side`'s copy, each logged `received` with its values; one that went onto an
/// equal stack is `destroyed` into it at once (as a merge, `docs/spec/items/inventory.md`).
fn receive(
    view: View<'_, Reads>,
    side: &mut Side,
    items: Vec<ItemInstance>,
    from: CharacterId,
    reference: u64,
    at: GameTime,
) -> Result<(), Refused> {
    let source: Box<str> = format!("trade {reference}").into();
    for item in items {
        let attributes = view.item_attributes(item.vnum).ok_or(Refused::Silent)?;
        let pocket = attributes.pocket;
        // Items of the equipment pocket never stack (`content` gives them a stack of 1 unless written otherwise).
        let stack = if pocket == Pocket::Equipment {
            1
        } else {
            attributes.stack.max(1)
        };
        let (id, vnum, amount) = (item.id, item.vnum, item.amount);
        let detail = format!(
            r#"{{"from":{},"ref":{reference},"rarity":{},"upgrade":{}}}"#,
            from.get(),
            item.rarity.get(),
            item.upgrade
        );
        let added = side
            .items
            .add(item, pocket, stack)
            .map_err(|_| Refused::One(side.player, NO_ROOM))?;
        side.items.log(ItemEvent {
            at,
            kind: ItemEventKind::Received,
            item: Some(id),
            vnum,
            amount,
            source: source.clone(),
            detail: Some(detail.into()),
        });
        let place = match added {
            Added::New { place } => place,
            Added::Stacked { place, item: into } => {
                let held = side.items.get(place).map_or(amount, |held| held.amount);
                side.items.log(ItemEvent {
                    at,
                    kind: ItemEventKind::Destroyed,
                    item: Some(id),
                    vnum,
                    amount,
                    source: source.clone(),
                    detail: Some(format!(r#"{{"merged_into":{}}}"#, into.get()).into()),
                });
                side.items.log(ItemEvent {
                    at,
                    kind: ItemEventKind::Changed,
                    item: Some(into),
                    vnum,
                    amount: held,
                    source: source.clone(),
                    detail: Some(format!(r#"{{"merged":{},"added":{amount},"amount":{held}}}"#, id.get()).into()),
                });
                place
            }
        };
        if let ItemPlace::Pocket(pocket, slot) = place {
            side.changed.push((pocket, slot));
        }
    }
    Ok(())
}

/// Applies a planned transfer: both inventories, both trades ended, the gold, the held answers, the joint save.
fn apply(ctx: &mut Ctx<'_>, first: Side, second: Side, reference: u64) {
    let source = format!("trade {reference}");
    // Each side's net change of gold, checked by `plan` against the same limit in this step: it cannot be refused.
    let gold = [
        (first.player, second.character, second.offer.gold, first.offer.gold),
        (second.player, first.character, first.offer.gold, second.offer.gold),
    ];
    let players = [first.player, second.player];
    for side in [first, second] {
        if let Some(p) = ctx.player_mut(side.player) {
            *p.items_mut() = side.items;
            p.end_trade();
        }
        for (pocket, slot) in dedup(side.changed) {
            ctx.emit(Event::PocketSlotChanged {
                player: side.player,
                pocket,
                slot,
            });
        }
    }
    for (player, other, received, given) in gold {
        let delta = i128::from(received) - i128::from(given);
        if let Ok(delta @ (i64::MIN..=-1 | 1..)) = i64::try_from(delta) {
            let detail = format!(r#"{{"with":{},"trade":{reference}}}"#, other.get());
            let _ = ctx.change_gold(player, delta, &source, Some(&detail));
        }
    }
    for player in players {
        let gold = ctx.player(player).map_or(0, |p| p.progress().gold());
        let mut held = ctx.hold(player);
        held.send(&ExchangeClose {
            outcome: ExchangeOutcome::Completed,
        });
        held.send(&Gold { gold, bank: 0 });
    }
    ctx.save_joint(players[0], players[1]);
}

/// The slots of `changed`, each once, in order.
fn dedup(mut changed: Vec<(Pocket, u8)>) -> Vec<(Pocket, u8)> {
    changed.sort_unstable_by_key(|&(pocket, slot)| (pocket.code(), slot));
    changed.dedup();
    changed
}
