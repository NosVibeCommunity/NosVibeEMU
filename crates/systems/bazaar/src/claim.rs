//! Claiming a listing (`c_scalc`, D156, D167): the seller takes back the unsold rest (its item, with its number) and
//! the gold of the sold part less the sale fee, in one transaction with the listing's deletion. The realm locks the
//! listing first, so no buy lands meanwhile. A full inventory or gold past the limit refuses (never a parcel, never
//! the bank).

use crate::window::{self, Throttle};
use crate::{Reads, messages, search};
use game_api::items::{ItemEvent, ItemEventKind, ItemPlace};
use game_api::realm::{BazaarOp, BazaarOpKind, RealmOp, RealmOpId, RealmRequest, RealmWrite};
use game_api::{Ctx, Event, PacketError, PlayerKey};
use ids::CharacterId;
use packets::bazaar::{BazaarClaim, ClaimResult};
use packets::rewards::Gold;

/// `c_scalc <listing> …`: claim one's listing (to cancel one for sale, or collect one that ended or sold out).
///
/// Source: reference servers, the `c_scalc` handler (the window, the owner).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `c_scalc`; [`PacketError::NotNow`] when the window check fails or
/// the player is busy.
pub fn claim(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: BazaarClaim = game_api::decode(line)?;
    window::checked(ctx, player, Throttle::None)?;
    if ctx.durable(player).is_err() || ctx.player(player).is_some_and(|p| p.trade().is_some()) {
        return Err(PacketError::NotNow);
    }
    let character = search::character(ctx, player)?;
    let now = ctx.wall_now().0;
    ctx.realm(RealmRequest::Reserve {
        character,
        op: RealmOp::Bazaar(Box::new(BazaarOp {
            kind: BazaarOpKind::Claim,
            character,
            listing: packet.listing,
            amount: 0,
            price: 0,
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

/// The sale fee and profit of `gold_held` at `percent`: the fee rounded down, the rest paid.
///
/// D167: a percent of the sold total (the reference takes `floor(price × 0.05) × sold / amount`, which under-charges
/// by the amount: research 3 §B6.3).
#[must_use]
pub const fn profit(gold_held: u64, percent: u8) -> (u64, u64) {
    let fee = gold_held / 100 * percent as u64 + gold_held % 100 * percent as u64 / 100;
    (fee, gold_held - fee)
}

/// The realm reserved a claim: the window still open and no trade (review R1-4), room for the rest and room under the gold limit for the profit (else refused and
/// abandoned); the rest comes back with its number (`received` from the bazaar; a sold-out listing's item comes back
/// empty and is gone: `received` of 0 then `destroyed`), the profit is paid (`bazaar claim <listing>`), and `rc_scalc`
/// is held until the save deletes the listing with it.
pub fn reserved(ctx: &mut Ctx<'_>, character: CharacterId, op_id: RealmOpId, op: &BazaarOp) {
    let Some(player) = ctx.world().player_by_character(character) else {
        return;
    };
    let Some(listing) = op.item.as_deref() else {
        return;
    };
    let refuse = |ctx: &mut Ctx<'_>, text| {
        ctx.send_now(player, &ClaimResult::Refused);
        messages::info(ctx, player, text);
    };
    let Some(mut item) = search::item_of(listing) else {
        return refuse(ctx, messages::BUSY);
    };
    if ctx.durable(player).is_err() || !window::still_open(ctx, player) {
        return refuse(ctx, messages::BUSY);
    }
    let left = listing.left();
    let (taxes, profit) = profit(listing.gold_held, listing.sale_fee_percent);
    let limit = ctx.gold_limit();
    if ctx
        .player(player)
        .is_none_or(|p| p.progress().gold().saturating_add(profit) > limit)
    {
        return refuse(ctx, messages::GOLD_LIMIT);
    }
    let place = if left > 0 {
        let pocket = ctx.view::<Reads>().item_attributes(item.vnum).map(|a| a.pocket);
        let free = pocket.and_then(|pocket| Some((pocket, ctx.player(player)?.items().first_free(pocket)?)));
        let Some((pocket, slot)) = free else {
            return refuse(ctx, messages::NO_ROOM);
        };
        Some((pocket, slot))
    } else {
        None
    };
    let (id, vnum, rarity, upgrade) = (item.id, item.vnum, item.rarity.get(), item.upgrade);
    let reference = listing.id;
    let now = ctx.now();
    let received = ItemEvent {
        at: now,
        kind: ItemEventKind::Received,
        item: Some(id),
        vnum,
        amount: left,
        source: format!("bazaar claim {reference}").into(),
        detail: Some(format!(r#"{{"from":"bazaar","ref":{reference},"rarity":{rarity},"upgrade":{upgrade}}}"#).into()),
    };
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    match place {
        Some((pocket, slot)) => {
            item.amount = left;
            if p.items_mut().insert(ItemPlace::Pocket(pocket, slot), item).is_err() {
                return refuse(ctx, messages::NO_ROOM);
            }
            p.items_mut().log(received);
        }
        None => {
            // Everything sold: the listing's item comes back empty and is gone, so its `sent` pairs.
            p.items_mut().log(received);
            p.items_mut().log(ItemEvent {
                at: now,
                kind: ItemEventKind::Destroyed,
                item: Some(id),
                vnum,
                amount: 0,
                source: format!("bazaar claim {reference}").into(),
                detail: Some(format!(r#"{{"sold_out":{reference}}}"#).into()),
            });
        }
    }
    if profit > 0 {
        let detail = format!(r#"{{"listing":{reference},"sold":{},"fee":{taxes}}}"#, listing.sold);
        // Checked above, in this step: the gold stays under the limit.
        let _ = ctx.change_gold(
            player,
            i64::try_from(profit).unwrap_or(i64::MAX),
            &format!("bazaar claim {reference}"),
            Some(&detail),
        );
    }
    ctx.hold(player).send(&ClaimResult::Claimed {
        price: listing.price,
        sold: listing.sold,
        amount: listing.amount,
        taxes,
        profit,
        vnum: vnum.get(),
    });
    let gold = ctx.player(player).map_or(0, |p| p.progress().gold());
    ctx.hold(player).send(&Gold { gold, bank: 0 });
    if let Some((pocket, slot)) = place {
        ctx.emit(Event::PocketSlotChanged { player, pocket, slot });
    }
    ctx.save_with(player, op_id, op.write.clone());
}
