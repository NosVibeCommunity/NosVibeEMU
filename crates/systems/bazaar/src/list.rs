//! Listing an item (`c_reg`, D155, D156, D167): checked here against `bazaar.toml`, reserved by the realm (its
//! listing limit), then the item leaves the inventory whole with its number (a part of a stack is split off first,
//! with a new number), the listing fee is paid, and the seller's save writes the listing's row with it.

use crate::window::{self, Throttle};
use crate::{Reads, messages, search};
use content::{ItemFacts, ItemFlag};
use game_api::items::text::write_item;
use game_api::items::{ItemEvent, ItemEventKind, ItemInstance, ItemPlace};
use game_api::realm::{BazaarOp, BazaarOpKind, Listing, RealmOp, RealmOpId, RealmRequest, RealmWrite, SearchKeys};
use game_api::{Ctx, Event, PacketError, PlayerKey};
use ids::{CharacterId, ItemKind, Pocket};
use packets::bazaar::{BazaarRegister, BazaarRegistered};
use packets::chat::ChatColor;
use packets::rewards::Gold;

/// A day, in microseconds.
const DAY: i64 = crate::medal::DAY_MICROS;

/// What a `c_reg` names, checked: the item, its place and how many.
struct Checked {
    item: ItemInstance,
    amount: u16,
    price: u64,
    days: u16,
    medal: bool,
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
    let medal = window::checked(ctx, player, Throttle::Request)?;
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
            write: RealmWrite::None,
        })),
    });
    Ok(())
}

/// The checks of a `c_reg` against the player's item and gold and `bazaar.toml`; the text the player is told when one
/// fails.
fn check(ctx: &Ctx<'_>, player: PlayerKey, packet: &BazaarRegister, medal: bool) -> Result<Checked, &'static str> {
    let pocket = Pocket::from_code(packet.pocket_code())
        .filter(|pocket| {
            matches!(
                pocket,
                Pocket::Equipment | Pocket::Main | Pocket::Etc | Pocket::Specialist
            )
        })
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
    let fee = rules.listing_fee(medal, total, days);
    if packet.tax != fee {
        return Err(messages::RESYNC);
    }
    if p.progress().gold() < fee {
        return Err(messages::NOT_ENOUGH_GOLD);
    }
    Ok(Checked {
        item,
        amount: packet.amount,
        price: packet.price,
        days,
        medal,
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
    let mut text = String::new();
    let _ = write_item(&mut text, item);
    let now = ctx.wall_now().0;
    let rules = ctx.view::<Reads>().bazaar_rules();
    Listing {
        id,
        seller,
        seller_name: ctx.player(player).map_or_else(Box::default, |p| p.name.clone()),
        item_id: item.id,
        vnum: item.vnum.get(),
        item: text.into_boxed_str(),
        amount: checked.amount,
        sold: 0,
        price: checked.price,
        package: false,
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

/// The realm reserved a listing: the item (still there, as many) leaves the inventory with a `sent` to the bazaar (a
/// part split off first, `created` with its own number), the fee is paid (`bazaar fee <listing>`), `rc_reg 1` and the
/// lines are held, and the save writes the listing's row with it. Anything changed meanwhile: abandoned (the realm
/// releases the reservation).
pub fn reserved(ctx: &mut Ctx<'_>, character: CharacterId, op_id: RealmOpId, op: &BazaarOp) {
    let Some(player) = ctx.world().player_by_character(character) else {
        return;
    };
    let Some(listing) = op.item.as_deref() else {
        return;
    };
    let item: Option<ItemInstance> = search::item_of(listing);
    let Some(listed) = item else {
        messages::info(ctx, player, messages::BUSY);
        return;
    };
    let fee = ctx.view::<Reads>().bazaar_rules().listing_fee(
        listing.medal,
        listing.price.saturating_mul(u64::from(listing.amount)),
        listing.days,
    );
    // The item listed from: the whole item (its number), or the stack the part comes from (the same values).
    let found = ctx.player(player).and_then(|p| {
        let items = p.items();
        match items.find(listed.id) {
            Some(place) => Some((place, listed.id)),
            None => items
                .items()
                .filter(|(place, _)| matches!(place, ItemPlace::Pocket(..)))
                .find(|(_, item)| {
                    item.vnum == listed.vnum && item.amount > listing.amount && same_values(item, &listed)
                })
                .map(|(place, item)| (place, item.id)),
        }
    });
    let ok = ctx.durable(player).is_ok()
        && ctx.player(player).is_some_and(|p| p.progress().gold() >= fee)
        && found.is_some_and(|(place, _)| {
            ctx.player(player)
                .and_then(|p| p.items().get(place))
                .is_some_and(|item| item.amount >= listing.amount && item.bound.is_none())
        });
    let Some((place, from)) = found.filter(|_| ok) else {
        messages::info(ctx, player, messages::OFFER_UPDATED);
        return;
    };
    let now = ctx.now();
    let reference = listing.id;
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    let items = p.items_mut();
    let whole = from == listed.id;
    if whole {
        items.remove(place);
    } else {
        if let Some(stack) = items.get_mut(place) {
            stack.amount -= listing.amount;
        }
        items.log(ItemEvent {
            at: now,
            kind: ItemEventKind::Created,
            item: Some(listed.id),
            vnum: listed.vnum,
            amount: listing.amount,
            source: format!("bazaar list {reference}").into(),
            detail: Some(
                format!(
                    r#"{{"split_from":{},"rarity":{},"upgrade":{}}}"#,
                    from.get(),
                    listed.rarity.get(),
                    listed.upgrade
                )
                .into(),
            ),
        });
    }
    items.log(ItemEvent {
        at: now,
        kind: ItemEventKind::Sent,
        item: Some(listed.id),
        vnum: listed.vnum,
        amount: listing.amount,
        source: format!("bazaar list {reference}").into(),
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
    if let ItemPlace::Pocket(pocket, slot) = place {
        ctx.emit(Event::PocketSlotChanged { player, pocket, slot });
    }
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
