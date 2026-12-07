//! The bazaar's lines, in English (the client's texts where it has one: research 3 §B; the reference's dialog keys
//! otherwise), and how they are shown.

use crate::Reads;
use content::Lang;
use game_api::realm::{RealmAnswerKind, Refusal};
use game_api::{Ctx, PlayerKey};
use ids::{CharacterId, ItemVnum, TextKey, TextTable};
use packets::bazaar::{BuyResult, ClaimResult};
use packets::chat::{ChatColor, ChatText, MessageKind, ScreenMessage, Speech};
use packets::entity::EntityRef;
use packets::ui::Info;

/// CS 11868: the notice when the window opens.
pub const NOTICE: &str = "Please note that you can be attacked while you have the NosBazaar open.";
/// CS 11869: `c_skill` without a medal.
pub const NEEDS_MEDAL: &str = "With the NosMerchant Medal you can use the NosBazaar on all general maps at any time.";
/// `c_skill` off a general map (the reference's `INFORMATION_SHOUTMESSAGE_MUST_BE_IN_CLASSIC_MAP`).
pub const GENERAL_MAP: &str = "You can only do this on a general map.";
/// CS 11844: the medal ended while the window was open.
pub const MEDAL_EXPIRED: &str = "Your NosMerchant Medal has expired. Close the NosBazaar menu and open it again.";
/// CS 11845: at login with a medal in force.
pub const MEDAL_ACTIVE: &str = "The NosMerchant Medal effect is active.";
/// A medal used while one is in force.
pub const MEDAL_ALREADY: &str = "A NosMerchant Medal is already active.";
/// CS 11839: an item the bazaar does not take.
pub const CANNOT_LIST: &str = "This item cannot be listed.";
/// CS 3464: a listing's total above the limit.
pub const TOTAL_TOO_HIGH: &str = "The total amount exceeds the limit.";
/// CS 11829: a price per piece above the limit.
pub const PRICE_TOO_HIGH: &str = "The price per piece is too high.";
/// A listing fee other than the client computed (the reference's `BAZAAR_INFO_RESYNC`).
pub const RESYNC: &str = "The listing fee has changed. Try again.";
/// CS 11833: not enough gold for the fee or the price.
pub const NOT_ENOUGH_GOLD: &str = "You do not have enough gold.";
/// CS 11834: not enough of the item.
pub const NOT_ENOUGH_ITEMS: &str = "You do not have enough items.";
/// CS 11840: the listing limit.
pub const TOO_MANY: &str =
    "You cannot list any more items. (If you use a NosMerchant Medal you can list up to 100 items at the same time.)";
/// CS 11828: listed.
pub const LISTED: &str = "The items have been successfully added to the NosBazaar.";
/// CS 11831: the listing changed under the buyer.
pub const OFFER_UPDATED: &str = "The offer has been updated. The purchase has been aborted.";
/// CS 11841: no room for what comes back.
pub const NO_ROOM: &str = "There is not enough space in your inventory.";
/// CS 11835: a claim above the gold limit.
pub const GOLD_LIMIT: &str = "You cannot accept the Gold as you would exceed the maximum Gold limit.";
/// One's own listing.
pub const OWN_LISTING: &str = "You cannot buy your own items.";
/// A price change refused (the reference's `BAZAAR_INFO_RESYNC`).
pub const CHANGE_FAILED: &str = "Item price change failed. Try again.";
/// The realm cannot take it now.
pub const BUSY: &str = "The NosBazaar is busy. Try again.";

/// A line in a colour to one player, the player as the speaker.
pub fn chat(ctx: &mut Ctx<'_>, player: PlayerKey, color: ChatColor, text: &str) {
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    ctx.send(
        player,
        &Speech {
            speaker: EntityRef::player(character).into(),
            color,
            message: ChatText::new(text),
        },
    );
}

/// A message in the middle of the screen.
pub fn middle(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    ctx.send(
        player,
        &ScreenMessage {
            kind: MessageKind::Middle,
            message: ChatText::new(text),
        },
    );
}

/// A refusal's dialog, at once (never behind a held answer).
pub fn info(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    ctx.send_now(player, &Info::new(text));
}

/// An item's name (empty when the content lacks it).
#[must_use]
pub fn item_name<'c>(ctx: &Ctx<'c>, vnum: ItemVnum) -> &'c str {
    let view = ctx.view::<Reads>();
    view.item_attributes(vnum)
        .and_then(|attributes| view.text(Lang::Uk, TextKey::new(TextTable::Item, attributes.name)))
        .unwrap_or("")
}

/// The reference's `BAZAAR_CHATMESSAGE_ITEM_ADDED`.
#[must_use]
pub fn added(amount: u16, name: &str) -> String {
    format!("{amount}x {name} - added to NosBazaar.")
}

/// The seller's line when a sale of its listing is stored, on whatever channel it is (green).
///
/// Source: reference servers, the buy handler's notice to the owner (`BAZAAR_CHATMESSAGE_ITEM_SOLD`, green).
pub fn sold(ctx: &mut Ctx<'_>, seller: CharacterId, vnum: u32, amount: u16) {
    let Some(player) = ctx.world().player_by_character(seller) else {
        return;
    };
    let name = item_name(ctx, ItemVnum::new(vnum));
    let line = format!("Your item {amount}x {name} has been sold in NosBazaar.");
    chat(ctx, player, ChatColor::GREEN, &line);
}

/// A reservation the realm refused: the operation's refused answer and why.
pub fn refused(ctx: &mut Ctx<'_>, character: CharacterId, kind: RealmAnswerKind, why: Refusal) {
    let Some(player) = ctx.world().player_by_character(character) else {
        return;
    };
    let text = match (kind, why) {
        (_, Refusal::Busy | Refusal::Failed | Refusal::Absent) => BUSY,
        (RealmAnswerKind::BazaarList, Refusal::Limit) => TOO_MANY,
        (RealmAnswerKind::BazaarBuy, Refusal::Forbidden) => OWN_LISTING,
        (RealmAnswerKind::BazaarModify, _) => CHANGE_FAILED,
        _ => OFFER_UPDATED,
    };
    match kind {
        RealmAnswerKind::BazaarBuy => ctx.send_now(player, &BuyResult::Refused),
        RealmAnswerKind::BazaarClaim => ctx.send_now(player, &ClaimResult::Refused),
        _ => {}
    }
    info(ctx, player, text);
}
