//! Buying from a listing (`c_buy`, D156, D167): checked here (gold, room), reserved by the realm (the listing
//! exists, for sale, at the price the buyer saw, enough left, a package whole, not one's own; locked against other
//! buyers and the seller's claim), then the buyer gets a new item of the listing's values and pays, held and saved
//! with the listing's sale in one transaction.

use crate::window::{self, Refused, Throttle};
use crate::{Reads, messages, search};
use game_api::items::{ItemEvent, ItemEventKind, ItemPlace};
use game_api::realm::{BazaarOp, BazaarOpKind, RealmOp, RealmOpId, RealmRequest, RealmWrite};
use game_api::{Ctx, Event, PacketError, PlayerKey};
use ids::{CharacterId, ItemVnum, Pocket};
use packets::bazaar::{BazaarBuy, BuyResult};
use packets::rewards::Gold;

/// The pocket a listing's item goes to, and its first free slot there.
fn room(ctx: &Ctx<'_>, player: PlayerKey, vnum: ItemVnum) -> Option<(Pocket, u8)> {
    let pocket = ctx.view::<Reads>().item_attributes(vnum)?.pocket;
    let slot = ctx.player(player)?.items().first_free(pocket)?;
    Some((pocket, slot))
}

/// `c_buy <listing> <vnum> <amount> <price>`: buy at the price seen.
///
/// Source: reference servers, the `c_buy` handler and the buy event (the window, the delay, the gold for the whole
/// before anything; the realm's checks); D167 (a full inventory refuses: never a parcel).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `c_buy`; [`PacketError::NotNow`] when the window check fails or
/// the player is busy.
pub fn buy(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: BazaarBuy = game_api::decode(line)?;
    match window::checked(ctx, player, Throttle::Buy) {
        Ok(_) => {}
        // Inside its throttle: refused, so the client's window does not wait (review R1-6).
        Err(Refused::Throttled) => {
            ctx.send_now(player, &BuyResult::Refused);
            return Ok(());
        }
        Err(refused) => return Err(refused.into()),
    }
    if ctx.durable(player).is_err() || ctx.player(player).is_some_and(|p| p.trade().is_some()) {
        return Err(PacketError::NotNow);
    }
    let gold = ctx.player(player).map_or(0, |p| p.progress().gold());
    let total = packet.price.checked_mul(u64::from(packet.amount));
    if packet.amount == 0 || total.is_none_or(|total| total > gold) {
        ctx.send_now(player, &BuyResult::Refused);
        messages::info(ctx, player, messages::NOT_ENOUGH_GOLD);
        return Ok(());
    }
    if room(ctx, player, ItemVnum::new(packet.vnum)).is_none() {
        ctx.send_now(player, &BuyResult::Refused);
        messages::info(ctx, player, messages::NO_ROOM);
        return Ok(());
    }
    let character = search::character(ctx, player)?;
    let now = ctx.wall_now().0;
    ctx.realm(RealmRequest::Reserve {
        character,
        op: RealmOp::Bazaar(Box::new(BazaarOp {
            kind: BazaarOpKind::Buy,
            character,
            listing: packet.listing,
            amount: packet.amount,
            price: packet.price,
            now,
            max_listings: 0,
            page_size: 0,
            item: None,
            source: None,
            write: RealmWrite::None,
        })),
    });
    Ok(())
}

/// The realm reserved a purchase: the window still open and no trade (review R1-4), gold and room checked again
/// (else abandoned), the buyer gets a new item numbered
/// from the shard's block with the listing's values (`created`, from the bazaar, `split_from` the listing's item: the
/// listing keeps its item until its seller claims), pays (`bazaar buy <listing>`), and `rc_buy 1` is held until the
/// save writes the sale with it.
pub fn reserved(ctx: &mut Ctx<'_>, character: CharacterId, op_id: RealmOpId, op: &BazaarOp) {
    let Some(player) = ctx.world().player_by_character(character) else {
        return;
    };
    let Some(listing) = op.item.as_deref() else {
        return;
    };
    let refuse = |ctx: &mut Ctx<'_>, text| {
        ctx.send_now(player, &BuyResult::Refused);
        messages::info(ctx, player, text);
    };
    let Some(mut item) = search::item_of(listing) else {
        return refuse(ctx, messages::BUSY);
    };
    if !window::still_open(ctx, player) {
        return refuse(ctx, messages::BUSY);
    }
    let total = listing.price.saturating_mul(u64::from(op.amount));
    if ctx.durable(player).is_err() || ctx.player(player).is_none_or(|p| p.progress().gold() < total) {
        return refuse(ctx, messages::NOT_ENOUGH_GOLD);
    }
    let Some((pocket, slot)) = room(ctx, player, item.vnum) else {
        return refuse(ctx, messages::NO_ROOM);
    };
    let Ok(id) = ctx.new_item_id(item.vnum) else {
        return refuse(ctx, messages::BUSY);
    };
    let from = item.id;
    item.id = id;
    item.amount = op.amount;
    let (vnum, rarity, upgrade) = (item.vnum, item.rarity.get(), item.upgrade);
    let reference = listing.id;
    let now = ctx.now();
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    if p.items_mut().insert(ItemPlace::Pocket(pocket, slot), item).is_err() {
        return refuse(ctx, messages::NO_ROOM);
    }
    p.items_mut().log(ItemEvent {
        at: now,
        kind: ItemEventKind::Created,
        item: Some(id),
        vnum,
        amount: op.amount,
        source: format!("bazaar buy {reference}").into(),
        detail: Some(
            format!(
                r#"{{"from":"bazaar","ref":{reference},"split_from":{},"seller":{},"rarity":{rarity},"upgrade":{upgrade}}}"#,
                from.get(),
                listing.seller.get()
            )
            .into(),
        ),
    });
    let detail = format!(
        r#"{{"listing":{reference},"amount":{},"price":{}}}"#,
        op.amount, listing.price
    );
    // Checked above, in this step: the gold suffices.
    let _ = ctx.change_gold(
        player,
        -i64::try_from(total).unwrap_or(i64::MAX),
        &format!("bazaar buy {reference}"),
        Some(&detail),
    );
    ctx.hold(player).send(&BuyResult::Bought {
        vnum: vnum.get(),
        seller: &listing.seller_name,
        amount: op.amount,
        price: listing.price,
        upgrade,
        rarity,
    });
    let gold = ctx.player(player).map_or(0, |p| p.progress().gold());
    ctx.hold(player).send(&Gold { gold, bank: 0 });
    ctx.emit(Event::PocketSlotChanged { player, pocket, slot });
    ctx.save_with(player, op_id, op.write.clone());
}
