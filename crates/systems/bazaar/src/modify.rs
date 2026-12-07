//! Changing a listing's price (`c_mod`, D167, owner question 5): only the seller's, while nothing of it sold and its
//! sale runs, within the limits of the tier it was listed in. The first `c_mod` asks (`qna` with the new listing fee);
//! the answer charges the fee and changes the price in one transaction, and the realm sends the seller's listings
//! again once it is stored.

use crate::window::{self, Throttle};
use crate::{Reads, messages, search};
use game_api::realm::{BazaarOp, BazaarOpKind, BazaarRequest, Listing, RealmOp, RealmOpId, RealmRequest, RealmWrite};
use game_api::{Ctx, PacketError, PlayerKey};
use ids::CharacterId;
use packets::bazaar::BazaarModify;
use packets::chat::ChatText;
use packets::rewards::Gold;
use packets::ui::{DialogAnswer, Question};
use std::borrow::Cow;

/// The new price's listing fee, if the price fits the listing's tier (its unit and total limits).
fn fee(ctx: &Ctx<'_>, listing: &Listing, price: u64) -> Option<u64> {
    let rules = ctx.view::<Reads>().bazaar_rules();
    let tier = rules.tier(listing.medal);
    if price == 0 || tier.max_unit_price.is_some_and(|most| price > most) {
        return None;
    }
    let total = price
        .checked_mul(u64::from(listing.amount))
        .filter(|total| *total <= tier.max_total_price)?;
    if crate::claim::profit(total, listing.sale_fee_percent).1 > ctx.gold_limit() {
        return None;
    }
    Some(rules.listing_fee(listing.medal, total, listing.days))
}

/// `c_mod <listing> <vnum> <amount> <price> <0|1>`: the question (0), or its answer (1).
///
/// Source: reference servers, the price change event (the question with the new fee, then the fee charged; the
/// owner, nothing sold, the limits of the listing's medal state).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `c_mod`; [`PacketError::NotNow`] when the window check fails or
/// the player is busy.
pub fn modify(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: BazaarModify = game_api::decode(line)?;
    // The question takes no throttle: its answer, sent at once, does (review R1-6).
    let throttle = if packet.confirmed == 0 {
        Throttle::None
    } else {
        Throttle::Modify
    };
    window::checked(ctx, player, throttle)?;
    let character = search::character(ctx, player)?;
    if packet.confirmed == 0 {
        ctx.realm(RealmRequest::Bazaar(BazaarRequest::Quote {
            character,
            listing: packet.listing,
            price: packet.price,
        }));
        return Ok(());
    }
    if ctx.durable(player).is_err() || ctx.player(player).is_some_and(|p| p.trade().is_some()) {
        return Err(PacketError::NotNow);
    }
    let now = ctx.wall_now().0;
    let page_size = ctx.view::<Reads>().bazaar_rules().doc().page_size;
    ctx.realm(RealmRequest::Reserve {
        character,
        op: RealmOp::Bazaar(Box::new(BazaarOp {
            kind: BazaarOpKind::Modify,
            character,
            listing: packet.listing,
            amount: 0,
            price: packet.price,
            now,
            max_listings: 0,
            page_size,
            item: None,
            source: None,
            write: RealmWrite::None,
        })),
    });
    Ok(())
}

/// The realm's answer to the question: `qna #c_mod^<listing>^0^0^<price>^1 <text with the fee>`, or refused.
pub fn quoted(ctx: &mut Ctx<'_>, character: CharacterId, price: u64, listing: Option<&Listing>) {
    let Some(player) = ctx.world().player_by_character(character) else {
        return;
    };
    let now = ctx.wall_now().0;
    let fee = listing
        .filter(|listing| listing.sold == 0 && listing.status(now) == game_api::realm::ListingStatus::ForSale)
        .and_then(|listing| Some((listing, fee(ctx, listing, price)?)));
    let Some((listing, fee)) = fee else {
        messages::info(ctx, player, messages::CHANGE_FAILED);
        return;
    };
    let arguments = [
        i64::try_from(listing.id).unwrap_or(i64::MAX),
        0,
        0,
        i64::try_from(price).unwrap_or(i64::MAX),
        1,
    ];
    let text = format!("Do you want to change the price to {price} gold? The listing fee is {fee} gold.");
    ctx.send(
        player,
        &Question {
            answer: DialogAnswer {
                header: "c_mod",
                arguments: Cow::Borrowed(&arguments),
            },
            message: ChatText::new(&text),
        },
    );
}

/// The realm reserved a price change: the window still open and no trade (review R1-4), the price within the
/// listing's tier and the fee paid (`bazaar mod <listing>`), else abandoned; the gold held until the save writes the
/// new price.
pub fn reserved(ctx: &mut Ctx<'_>, character: CharacterId, op_id: RealmOpId, op: &BazaarOp) {
    let Some(player) = ctx.world().player_by_character(character) else {
        return;
    };
    let Some(listing) = op.item.as_deref() else {
        return;
    };
    if !window::still_open(ctx, player) {
        messages::info(ctx, player, messages::BUSY);
        return;
    }
    let Some(fee) = fee(ctx, listing, op.price) else {
        messages::info(ctx, player, messages::CHANGE_FAILED);
        return;
    };
    if ctx.durable(player).is_err() || ctx.player(player).is_none_or(|p| p.progress().gold() < fee) {
        messages::info(ctx, player, messages::NOT_ENOUGH_GOLD);
        return;
    }
    if fee > 0 {
        let detail = format!(r#"{{"listing":{},"price":{}}}"#, listing.id, op.price);
        // Checked above, in this step: the gold suffices.
        let _ = ctx.change_gold(
            player,
            -i64::try_from(fee).unwrap_or(i64::MAX),
            &format!("bazaar mod {}", listing.id),
            Some(&detail),
        );
    }
    let gold = ctx.player(player).map_or(0, |p| p.progress().gold());
    ctx.hold(player).send(&Gold { gold, bank: 0 });
    ctx.save_with(player, op_id, op.write.clone());
}
