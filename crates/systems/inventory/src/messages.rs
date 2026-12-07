//! What the player is told, in English (the server's translations are not built: `docs/spec/world/portals.md`).
//!
//! Source of every text: reference server, its English game dialog texts (the key is named on each).

use game_api::{Ctx, PlayerKey};
use packets::chat::{ChatColor, ChatText, MessageKind, ScreenMessage, Speech};
use packets::entity::EntityRef;
use packets::ui::{Dialog, DialogAnswer, Question};
use std::borrow::Cow;

/// A refused `wear` (`ITEM_MESSAGE_CANT_WEAR`), in the chat in yellow.
pub const CANT_WEAR: &str = "You can't wear this item.";

/// A `wear` of a destroyed specialist card (`ITEM_SHOUTMESSAGE_CANT_WEAR_SP_DESTROYED`), in the middle of the screen.
pub const CARD_DESTROYED: &str = "You can't wear destroyed Specialist Card.";

/// A fairy of another element than the card worn transformed (`ITEM_SHOUTMESSAGE_FAIRY_WRONG_ELEMENT`), in the middle
/// of the screen.
pub const FAIRY_ELEMENT: &str = "The fairy element is different than the SP element!";

/// Taking the specialist card off while transformed (`SPECIALIST_CHATMESSAGE_SP_BLOCKED`), in the chat in yellow.
pub const CARD_BLOCKED: &str = "You can't change Specialist Card now!";

/// A partner's refused `wear` (`ITEM_MESSAGE_CANT_WEAR_PARTNER`), in the chat in yellow.
pub const PARTNER_CANT_WEAR: &str = "Your partner can't wear this item.";

/// A partner's card in its cooldown after turning back (`PARTNER_SHOUTMESSAGE_SP_IN_COOLDOWN`), in the middle of the
/// screen.
#[must_use]
pub fn partner_card_cooldown(seconds: u64) -> String {
    format!("Partner Specialist Card is in cooldown - {seconds} sec.")
}

/// A `wear` below the item's job level (`INFORMATION_MESSAGE_LOW_JOB`), in the chat in yellow.
pub const LOW_JOB: &str = "Your job level is too low!";

/// The bind question of `wear` (`ITEM_DIALOG_ASK_BIND`).
pub const ASK_BIND: &str =
    "Do you want to wear that item? It will bind this item to your character and make it unavailable for trading.";

/// A take-off into a full pocket (`INTERACTION_MESSAGE_NOT_ENOUGH_PLACE`), in the middle of the screen and in the chat.
pub const NO_ROOM: &str = "Not enough space in inventory!";

/// Gold picked up, or an item moved, worn, taken off, destroyed or picked up, while a durable answer is held (D141;
/// ours: the reference has no such state), in the chat: the held `gold` and `ivn` packets would overwrite what is shown
/// (council P7A N4, P7B U3).
pub const BUSY: &str = "Your last action is still being saved. Try again in a moment.";

/// Whether `player` waits for a durable answer, told so in the chat when it does: an action that changes its gold or
/// its items' places refuses then, since the held answer's `gold` and `ivn` lines, released later, would overwrite
/// what the action showed (council P7B U3).
pub fn busy(ctx: &mut Ctx<'_>, player: PlayerKey) -> bool {
    if !ctx.busy(player) {
        return false;
    }
    // At once, not behind the held answer it is about (PR #19 B4).
    if let Some(character) = ctx.player(player).map(game_api::Player::character) {
        let line = Speech {
            speaker: EntityRef::player(character).into(),
            color: ChatColor::YELLOW,
            message: ChatText::new(BUSY),
        };
        ctx.send_now(player, &line);
    }
    true
}

/// Whether `player` is in a trade (D166, `docs/spec/trade/exchange.md` §6): moving, wearing, destroying and using
/// pocket items is refused silently then, so what the other side was shown is what the trade moves.
///
/// Source: reference server, the item move, destroy and use handlers (each refuses while the player is in an exchange).
#[must_use]
pub fn trading(ctx: &Ctx<'_>, player: PlayerKey) -> bool {
    ctx.player(player).is_some_and(|p| p.trade().is_some())
}

/// The first question of `b_i` (`INVENTORY_DIALOG_ASK_TO_DELETE`).
pub const ASK_DESTROY: &str = "Do you want to delete this item?";

/// The second question of `b_i` (`INVENTORY_DIALOG_SURE_TO_DELETE`).
pub const SURE_DESTROY: &str =
    "Are you sure you want to delete this item? This action cannot be undone and the item will be lost forever.";

/// A chat line in yellow, said by the player itself (the reference server's information line: `say`, colour 10).
pub fn say(ctx: &mut Ctx<'_>, player: PlayerKey, text: &'static str) {
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    let line = Speech {
        speaker: EntityRef::player(character).into(),
        color: ChatColor::YELLOW,
        message: ChatText::new(text),
    };
    ctx.send(player, &line);
}

/// A message in the middle of the screen (`msg 0`).
pub fn middle(ctx: &mut Ctx<'_>, player: PlayerKey, text: &'static str) {
    let line = ScreenMessage {
        kind: MessageKind::Middle,
        message: ChatText::new(text),
    };
    ctx.send(player, &line);
}

/// A message of the moment in the middle of the screen (`msg 0`).
pub fn middle_text(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    let line = ScreenMessage {
        kind: MessageKind::Middle,
        message: ChatText::new(text),
    };
    ctx.send(player, &line);
}

/// A question whose Yes sends `header` with `arguments` back (`qna`).
pub fn ask(ctx: &mut Ctx<'_>, player: PlayerKey, header: &'static str, arguments: &[i64], text: &'static str) {
    let question = Question {
        answer: DialogAnswer {
            header,
            arguments: Cow::Borrowed(arguments),
        },
        message: ChatText::new(text),
    };
    ctx.send(player, &question);
}

/// A dialog whose Yes and No each send a packet back (`dlg`).
pub fn dialog(
    ctx: &mut Ctx<'_>,
    player: PlayerKey,
    yes: (&'static str, &[i64]),
    no: (&'static str, &[i64]),
    text: &'static str,
) {
    let dialog = Dialog {
        yes: DialogAnswer {
            header: yes.0,
            arguments: Cow::Borrowed(yes.1),
        },
        no: DialogAnswer {
            header: no.0,
            arguments: Cow::Borrowed(no.1),
        },
        message: ChatText::new(text),
    };
    ctx.send(player, &dialog);
}
