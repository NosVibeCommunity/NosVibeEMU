//! Listing an item (`c_reg`, D155, D156, D167): checked here against `bazaar.toml`, reserved by the realm (its
//! listing limit), then the item leaves the inventory whole with its number (a part of a stack is split off first,
//! with a new number), the listing fee is paid, and the seller's save writes the listing's row with it. Once
//! reserved, the listing is taken only from the item the seller chose, at its place, still listable (review R1-3).

use crate::window::{self, Throttle};
use crate::{Reads, messages, search};
use content::{ItemFacts, ItemFlag};
use game_api::items::{ItemEvent, ItemEventKind, ItemInstance, ItemPlace, item_text};
use game_api::realm::{
    BazaarOp, BazaarOpKind, ListSource, Listing, RealmOp, RealmOpId, RealmRequest, RealmWrite, SearchKeys,
};
use game_api::{Ctx, Event, PacketError, PlayerKey};
use ids::{CharacterId, ItemKind, Pocket};
use packets::bazaar::{BazaarRegister, BazaarRegistered};
use packets::chat::ChatColor;
use packets::rewards::Gold;

/// A day, in microseconds.
const DAY: i64 = crate::medal::DAY_MICROS;

/// What a `c_reg` names, checked: the item, its place, how many and the listing fee agreed to.
struct Checked {
    item: ItemInstance,
    pocket: Pocket,
    slot: u8,
    amount: u16,
    price: u64,
    fee: u64,
    days: u16,
    medal: bool,
    /// Sold only whole (`c_reg`'s package flag, review R1-1).
    package: bool,
}

/// Whether the bazaar takes items from a pocket: the equipment, main, etc and specialist pockets (never what is worn).
const fn listable_pocket(pocket: Pocket) -> bool {
    matches!(
        pocket,
        Pocket::Equipment | Pocket::Main | Pocket::Etc | Pocket::Specialist
    )
}

/// Why a listing is refused, as the seller is told.
fn refuse(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) -> Result<(), PacketError> {
    messages::info(ctx, player, text);
    Ok(())
}

/// Whether an item may be listed: a definition the content has, not `cannot_sell` or `cannot_trade`, not bound, not
/// a quest item; a specialist card only when `bazaar.toml` allows cards, and never a destroyed one. Source: reference
/// servers, the `c_reg` checks (sellable, not bound, not quest; cards refused: D167 allows them, owner question 4).
fn listable(ctx: &Ctx<'_>, item: &ItemInstance) -> bool {
    let view = ctx.view::<Reads>();
    let (Some(stats), Some(attributes)) = (view.item(item.vnum), view.item_attributes(item.vnum)) else {
        return false;
    };
    let flagged = attributes
        .flags
        .iter()
        .any(|flag| matches!(flag, ItemFlag::CannotSell | ItemFlag::CannotTrade));
    let card_ok = stats.kind != ItemKind::Specialist
        || (view.bazaar_rules().doc().allow_specialist_cards && !item.specialist().destroyed);
    !flagged && item.bound.is_none() && !matches!(stats.kind, ItemKind::Quest1 | ItemKind::Quest2) && card_ok
}

/// `c_reg 0 <pocket> <slot> _ _ <duration> <package> <amount> <price> <tax> _`: list an item.
///
/// Source: reference servers, the `c_reg` handler (the window, the delay, the pocket codes, the item and amount, the
/// limits of the medal state, the duration's code, the fee the client computed recomputed and compared, the gold for
/// it, the listing limit); D167 (the official limits, the fee formulas, cards allowed).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `c_reg`; [`PacketError::NotNow`] when the window check fails or
/// the player is busy.
pub fn register(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: BazaarRegister = game_api::decode(line)?;
    let medal = window::checked(ctx, player, Throttle::List)?;
    if ctx.durable(player).is_err() || ctx.player(player).is_some_and(|p| p.trade().is_some()) {
        return Err(PacketError::NotNow);
    }
    let checked = match check(ctx, player, &packet, medal) {
        Ok(checked) => checked,
        Err(text) => return refuse(ctx, player, text),
    };
    let character = search::character(ctx, player)?;
    let Ok(id) = ctx.new_item_id(checked.item.vnum) else {
        return refuse(ctx, player, messages::BUSY);
    };
    // A part of a stack leaves as a new item: its number now, the split made once the realm reserved the listing.
    let mut listed = checked.item.clone();
    if checked.amount < checked.item.amount {
        let Ok(part) = ctx.new_item_id(checked.item.vnum) else {
            return refuse(ctx, player, messages::BUSY);
        };
        listed.id = part;
        listed.amount = checked.amount;
    }
    let listing = new_listing(ctx, player, character, id.get(), &listed, &checked);
    let view = ctx.view::<Reads>();
    let tier = view.bazaar_rules().tier(checked.medal);
    let (max_listings, page_size) = (tier.max_listings, view.bazaar_rules().doc().page_size);
    ctx.realm(RealmRequest::Reserve {
        character,
        op: RealmOp::Bazaar(Box::new(BazaarOp {
            kind: BazaarOpKind::List,
            character,
            listing: id.get(),
            amount: checked.amount,
            price: checked.price,
            now: listing.listed_at,
            max_listings,
            page_size,
            item: Some(Box::new(listing)),
            source: Some(ListSource {
                pocket: checked.pocket,
                slot: checked.slot,
                item: checked.item.id,
                fee: checked.fee,
            }),
            write: RealmWrite::None,
        })),
    });
    Ok(())
}

/// The checks of a `c_reg` against the player's item and gold and `bazaar.toml`; the text the player is told when one
/// fails.
fn check(ctx: &Ctx<'_>, player: PlayerKey, packet: &BazaarRegister, medal: bool) -> Result<Checked, &'static str> {
    let pocket = Pocket::from_code(packet.pocket_code())
        .filter(|pocket| listable_pocket(*pocket))
        .ok_or(messages::CANNOT_LIST)?;
    let place = ItemPlace::Pocket(pocket, packet.slot);
    let p = ctx.player(player).ok_or(messages::CANNOT_LIST)?;
    let item = p.items().get(place).ok_or(messages::NOT_ENOUGH_ITEMS)?.clone();
    let rules = ctx.view::<Reads>().bazaar_rules();
    let tier = rules.tier(medal);
    if packet.amount == 0 || packet.amount > tier.max_amount {
        return Err(messages::CANNOT_LIST);
    }
    if packet.amount > item.amount {
        return Err(messages::NOT_ENOUGH_ITEMS);
    }
    if !listable(ctx, &item) || (packet.amount < item.amount && item.lines.is_some()) {
        return Err(messages::CANNOT_LIST);
    }
    let days = rules
        .duration_days(medal, packet.duration)
        .ok_or(messages::CANNOT_LIST)?;
    if packet.price == 0 || tier.max_unit_price.is_some_and(|most| packet.price > most) {
        return Err(messages::PRICE_TOO_HIGH);
    }
    let total = packet
        .price
        .checked_mul(u64::from(packet.amount))
        .filter(|total| *total <= tier.max_total_price)
        .ok_or(messages::TOTAL_TOO_HIGH)?;
    let (_, max_profit) = crate::claim::profit(total, tier.sale_fee_percent);
    if max_profit > ctx.gold_limit() {
        return Err(messages::TOTAL_TOO_HIGH);
    }
    let fee = rules.listing_fee(medal, total, days);
    if packet.tax != fee {
        return Err(messages::RESYNC);
    }
    if p.progress().gold() < fee {
        return Err(messages::NOT_ENOUGH_GOLD);
    }
    Ok(Checked {
        item,
        pocket,
        slot: packet.slot,
        amount: packet.amount,
        price: packet.price,
        fee,
        days,
        medal,
        package: packet.package,
    })
}

/// The search keys of an item from the content (`bazaar.toml`'s tree and the item's definition).
#[must_use]
pub fn keys_of(ctx: &Ctx<'_>, item: &ItemInstance) -> SearchKeys {
    let view = ctx.view::<Reads>();
    let (Some(stats), Some(attributes)) = (view.item(item.vnum), view.item_attributes(item.vnum)) else {
        return SearchKeys::default();
    };
    let card = item.specialist();
    let keys = view.bazaar_rules().search_keys(
        stats,
        attributes,
        ItemFacts {
            rarity: item.rarity.get(),
            upgrade: item.upgrade,
            card_level: card.level,
            perfection: card.perfection.count,
        },
    );
    SearchKeys {
        category: keys.category,
        subs: keys.subs,
        level: keys.level,
        rarity: keys.rarity,
        upgrade: keys.upgrade,
    }
}

fn new_listing(
    ctx: &Ctx<'_>,
    player: PlayerKey,
    seller: CharacterId,
    id: u64,
    item: &ItemInstance,
    checked: &Checked,
) -> Listing {
    let now = ctx.wall_now().0;
    let rules = ctx.view::<Reads>().bazaar_rules();
    Listing {
        id,
        seller,
        seller_name: ctx.player(player).map_or_else(Box::default, |p| p.name.clone()),
        item_id: item.id,
        vnum: item.vnum.get(),
        item: item_text(item).into_boxed_str(),
        amount: checked.amount,
        sold: 0,
        price: checked.price,
        package: checked.package,
        medal: checked.medal,
        days: checked.days,
        listed_at: now,
        expires_at: now.saturating_add(i64::from(checked.days) * DAY),
        gold_held: 0,
        sale_fee_percent: rules.tier(checked.medal).sale_fee_percent,
        version: 1,
        keys: keys_of(ctx, item),
    }
}

/// The realm reserved a listing: the item the seller chose (still at its place in a listable pocket, still that item,
/// still listable, with as many and the same values) gives the listing: a part split off (`created` with its own
/// number), or the whole item with its number; a whole stack that grew meanwhile keeps the rest under a new number
/// (`created`, split from it), so no unit is lost. Then the listed item leaves with a `sent` to the bazaar, the fee is
/// paid (`bazaar fee <listing>`), `rc_reg 1` and the lines are held, and the save writes the listing's row with it.
/// The window closed, a trade opened or anything changed meanwhile: abandoned (the realm releases the reservation;
/// review R1-3, R1-4).
pub fn reserved(ctx: &mut Ctx<'_>, character: CharacterId, op_id: RealmOpId, op: &BazaarOp) {
    let Some(player) = ctx.world().player_by_character(character) else {
        return;
    };
    let (Some(listing), Some(source)) = (op.item.as_deref(), op.source) else {
        return;
    };
    let item: Option<ItemInstance> = search::item_of(listing);
    let Some(listed) = item else {
        messages::info(ctx, player, messages::BUSY);
        return;
    };
    if !window::still_open(ctx, player) {
        messages::info(ctx, player, messages::BUSY);
        return;
    }
    let total = listing.price.saturating_mul(u64::from(listing.amount));
    let fee = ctx
        .view::<Reads>()
        .bazaar_rules()
        .listing_fee(listing.medal, total, listing.days);
    if fee != source.fee {
        messages::info(ctx, player, messages::RESYNC);
        return;
    }
    if crate::claim::profit(total, listing.sale_fee_percent).1 > ctx.gold_limit() {
        messages::info(ctx, player, messages::TOTAL_TOO_HIGH);
        return;
    }
    let place = ItemPlace::Pocket(source.pocket, source.slot);
    let whole = listed.id == source.item;
    let found = ctx.player(player).and_then(|p| p.items().get(place)).cloned();
    let ok = listable_pocket(source.pocket)
        && ctx.durable(player).is_ok()
        && ctx.player(player).is_some_and(|p| p.progress().gold() >= fee)
        && found.as_ref().is_some_and(|item| {
            item.id == source.item
                && item.vnum == listed.vnum
                && same_values(item, &listed)
                && listable(ctx, item)
                && if whole {
                    item.amount >= listing.amount
                } else {
                    item.amount > listing.amount && item.lines.is_none()
                }
        });
    let Some(stack) = found.filter(|_| ok) else {
        messages::info(ctx, player, messages::OFFER_UPDATED);
        return;
    };
    // A whole stack that grew meanwhile (a pickup): the listed number leaves with the listing's amount, the rest stays
    // under a new number.
    let rest = if whole && stack.amount > listing.amount {
        let Ok(id) = ctx.new_item_id(stack.vnum) else {
            messages::info(ctx, player, messages::BUSY);
            return;
        };
        Some(id)
    } else {
        None
    };
    let now = ctx.now();
    let reference = listing.id;
    let source_text: Box<str> = format!("bazaar list {reference}").into();
    let split = |item: ids::ItemInstanceId, amount: u16| ItemEvent {
        at: now,
        kind: ItemEventKind::Created,
        item: Some(item),
        vnum: listed.vnum,
        amount,
        source: source_text.clone(),
        detail: Some(
            format!(
                r#"{{"split_from":{},"rarity":{},"upgrade":{}}}"#,
                source.item.get(),
                listed.rarity.get(),
                listed.upgrade
            )
            .into(),
        ),
    };
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    let items = p.items_mut();
    match (whole, rest) {
        (true, None) => {
            items.remove(place);
        }
        (true, Some(rest)) => {
            if let Some(kept) = items.get_mut(place) {
                kept.id = rest;
                kept.amount -= listing.amount;
            }
            items.log(split(rest, stack.amount - listing.amount));
        }
        (false, _) => {
            if let Some(kept) = items.get_mut(place) {
                kept.amount -= listing.amount;
            }
            items.log(split(listed.id, listing.amount));
        }
    }
    items.log(ItemEvent {
        at: now,
        kind: ItemEventKind::Sent,
        item: Some(listed.id),
        vnum: listed.vnum,
        amount: listing.amount,
        source: source_text.clone(),
        detail: Some(format!(r#"{{"to":"bazaar","ref":{reference}}}"#).into()),
    });
    let detail = format!(
        r#"{{"listing":{reference},"days":{},"medal":{}}}"#,
        listing.days, listing.medal
    );
    let paid = i64::try_from(fee).unwrap_or(i64::MAX);
    if fee > 0 {
        // Checked above, in this step: the gold suffices (a payment never passes the limit).
        let _ = ctx.change_gold(player, -paid, &format!("bazaar fee {reference}"), Some(&detail));
    }
    let name = messages::item_name(ctx, listed.vnum).to_owned();
    ctx.hold(player).send(&BazaarRegistered { ok: 1 });
    let gold = ctx.player(player).map_or(0, |p| p.progress().gold());
    ctx.hold(player).send(&Gold { gold, bank: 0 });
    messages::chat(ctx, player, ChatColor::YELLOW, &messages::added(listing.amount, &name));
    messages::middle(ctx, player, messages::LISTED);
    ctx.emit(Event::PocketSlotChanged {
        player,
        pocket: source.pocket,
        slot: source.slot,
    });
    ctx.save_with(player, op_id, op.write.clone());
}

/// Whether two items carry the same values (all but their number and amount): the stack a part was split from.
fn same_values(a: &ItemInstance, b: &ItemInstance) -> bool {
    a.rarity == b.rarity
        && a.upgrade == b.upgrade
        && a.bonus == b.bonus
        && a.bound == b.bound
        && a.lines == b.lines
        && a.expires_at == b.expires_at
}
