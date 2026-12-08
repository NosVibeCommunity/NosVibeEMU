//! What the player is told, in English (the server's translations are not built: `docs/spec/world/portals.md`).
//!
//! Source of every text: reference server, its English game dialog texts (the key is named on each), unless said.

use game_api::{Ctx, PlayerKey};
use packets::chat::{ChatColor, ChatText, MessageKind, ScreenMessage, Speech};
use packets::entity::EntityRef;
use packets::shops::{ShopMemo, memo_kind};

/// Not enough gold for a row (`INTERACTION_MESSAGE_NOT_ENOUGH_GOLD`): in the shop's log, or in the middle of the
/// screen for a skill.
pub const NOT_ENOUGH_GOLD: &str = "Not enough gold.";
/// Not enough reputation for a row priced in it (`INFORMATION_CHATMESSAGE_NOT_ENOUGH_REPUT`), in the shop's log.
pub const NOT_ENOUGH_REPUTATION: &str = "Not enough reputation!";
/// No room for what is bought or crafted (`INTERACTION_MESSAGE_NOT_ENOUGH_PLACE`).
pub const NO_ROOM: &str = "Not enough space in inventory!";
/// An item that may not be sold (`INTERACTION_LOG_ITEM_NOT_SELLABLE`), in the shop's log.
pub const NOT_SELLABLE: &str = "You can only sell tradable items in a private shop.";
/// A sale that would pass the gold limit (`INFORMATION_MESSAGE_MAX_GOLD`), in the shop's log.
pub const MAX_GOLD: &str = "Maximum amount of gold reached!";
/// A sale done (`SHOP_LOG_SELL_ITEM_VALID`), in the shop's log.
pub const SOLD: &str = "Transaction successful";
/// Learning or selling a skill while transformed (`INFORMATION_SHOUTMESSAGE_REMOVE_SP`), in the middle of the screen.
pub const REMOVE_CARD: &str = "If you want to learn a skill, you need to remove your Specialist card.";
/// A skill still cooling down (`SKILL_SHOUTMESSAGE_CANT_LEARN_COOLDOWN`), in the middle of the screen.
pub const COOLDOWN: &str = "You need to wait for skill cooldowns to finish before learning new ones.";
/// A skill known already (`SKILL_CHATMESSAGE_ALREADY_LEARNT`), in the chat in yellow.
pub const ALREADY_LEARNT: &str = "You have already learnt this skill.";
/// Not enough class points (`INFORMATION_SHOUTMESSAGE_NOT_ENOUGH_CP`), in the middle of the screen.
pub const NOT_ENOUGH_CP: &str = "Not enough CP.";
/// A skill of another class, or a passive skill no class may learn or a higher one is known
/// (`SKILL_SHOUTMESSAGE_CANT_LEARN`), in the middle of the screen.
pub const CANT_LEARN: &str = "You can't learn this skill.";
/// A passive skill above the level (`INFORMATION_SHOUTMESSAGE_TOO_LOW_LVL`), in the middle of the screen.
pub const LOW_LEVEL: &str = "Your level is too low!";
/// A skill above the job level (`INFORMATION_MESSAGE_LOW_JOB`), in the middle of the screen.
pub const LOW_JOB: &str = "Your job level is too low!";
/// An upgrade without its base skill (`SKILL_CHATMESSAGE_CANT_LEARN_NEED_BASE`), in the chat in yellow.
pub const NEED_BASE: &str = "You need to learn the basic skill first.";
/// The question before an upgrade replaces another of its kind (`SKILL_DIALOG_CONFIRM_REPLACE_UPGRADE`).
pub const REPLACE_UPGRADE: &str = "Do you want to replace the current skill upgrade of that type?";
/// A skill learned (`SKILL_SHOUTMESSAGE_LEARNED`), in the middle of the screen.
pub const LEARNED: &str = "You learned a new skill!";
/// A basic or passive skill offered for sale (`SKILL_CHATMESSAGE_NOT_TO_REFUND`), in the chat in yellow.
pub const NOT_REFUNDABLE: &str = "You can't refund this skill!";
/// A family upgrade asked for outside a family (task 8.5). Ours, in the families' words.
pub const FAMILY_NONE: &str = "You are not in a family.";
/// A family upgrade asked for by a member who is not the head (task 8.5). Ours: only the head buys them (the client's
/// Salim texts).
pub const FAMILY_HEAD_ONLY: &str = "Only the head of the family can buy family upgrades.";
/// A shop or crafting request while a durable answer is held (D141). Ours: the reference has no such state.
pub const BUSY: &str = "Your last action is still being saved. Try again in a moment.";

/// A purchase (`NPC_SHOP_LOG_PURCHASE`: `You bought {1}x {0}.`), in the shop's log.
#[must_use]
pub fn bought(name: &str, amount: u16) -> String {
    format!("You bought {amount}x {name}.")
}

/// Reputation spent (`INFORMATION_CHATMESSAGE_REPUT_DECREASE`: `Reputation decreased: -{0}!`), in the chat in red.
#[must_use]
pub fn reputation_spent(amount: u64) -> String {
    format!("Reputation decreased: -{amount}!")
}

/// An item crafted (`ITEM_SHOUTMESSAGE_CRAFTED_OBJECT`: `You have crafted {1}x {0}.`), in the middle of the screen.
#[must_use]
pub fn crafted(name: &str, amount: u16) -> String {
    format!("You have crafted {amount}x {name}.")
}

/// A line in the shop window's log (`s_memo`): an error or a balance.
pub fn memo(ctx: &mut Ctx<'_>, player: PlayerKey, kind: u8, text: &str) {
    ctx.send(
        player,
        &ShopMemo {
            kind,
            message: ChatText::new(text),
        },
    );
}

/// The busy refusal in the shop window's log (`s_memo 3`), at once: not behind the held answer it is about (PR #19
/// B4).
pub fn memo_busy(ctx: &mut Ctx<'_>, player: PlayerKey) {
    ctx.send_now(
        player,
        &ShopMemo {
            kind: memo_kind::ERROR,
            message: ChatText::new(BUSY),
        },
    );
}

/// The busy refusal in the chat in yellow, at once: not behind the held answer it is about (PR #19 B4).
pub fn say_busy(ctx: &mut Ctx<'_>, player: PlayerKey) {
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    ctx.send_now(
        player,
        &Speech {
            speaker: EntityRef::player(character).into(),
            color: ChatColor::YELLOW,
            message: ChatText::new(BUSY),
        },
    );
}

/// An error in the shop window's log (`s_memo 3`).
pub fn memo_error(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    memo(ctx, player, memo_kind::ERROR, text);
}

/// A chat line said by the player itself, in `color`.
pub fn say(ctx: &mut Ctx<'_>, player: PlayerKey, color: ChatColor, text: &str) {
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

/// A message in the middle of the screen (`msg 0`).
pub fn middle(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    ctx.send(
        player,
        &ScreenMessage {
            kind: MessageKind::Middle,
            message: ChatText::new(text),
        },
    );
}
