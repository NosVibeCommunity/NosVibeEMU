//! The trade's lines, in English (reference server, the game dialog keys named on each), and how they are sent.

use game_api::{Ctx, PlayerKey};
use packets::chat::{ChatColor, ChatText, MessageKind, ScreenMessage, Speech};
use packets::entity::EntityRef;
use packets::ui::{Info, Modal};

/// `TRADE_DIALOG_INCOMING_EXCHANGE`: the invitation's dialog, `{0}` the requester, `{1}` its level, `{2}` its hero
/// level.
pub const INCOMING: &str = "Player {0} [{1}(+{2})Lv.] wants to trade with you.";
/// `TRADE_DIALOG_ASK_FOR_TRADE`: to the requester, `{0}` the one asked.
pub const ASKED: &str = "You asked for a trade with {0}.";
/// `TRADE_MODAL_ALREADY_IN_EXCHANGE`: either side is in a trade.
pub const ALREADY_TRADING: &str = "This player is already trading.";
/// `INFORMATION_INFO_PLAYER_IN_BATTLE`: the other side fought in the last 10 s, `{0}` its name.
pub const PLAYER_IN_BATTLE: &str = "Player {0} is in battle.";
/// `TRADE_INFO_PLAYER_IN_BATTLE`: the player itself fought in the last 10 s.
pub const YOU_IN_BATTLE: &str = "You can't trade during combat.";
/// `TRADE_CHATMESSAGE_BLOCKED`: the other side blocks trades (`gop 1`), in red.
pub const BLOCKS_TRADES: &str = "User has blocked trades!";
/// `BLACKLIST_INFO_BLOCKING`: the player blacklisted the other.
pub const BLACKLIST_BLOCKING: &str = "This player is on your blacklist.";
/// `BLACKLIST_INFO_BLOCKED`: the other blacklisted the player.
pub const BLACKLIST_BLOCKED: &str = "You have been blocked.";
/// `TRADE_CHATMESSAGE_REFUSED`: to the requester, `{0}` the one who declined.
pub const REFUSED: &str = "Player {0} refused your trade request.";
/// `TRADE_CHATMESSAGE_YOU_REFUSED`: to the one who declined.
pub const YOU_REFUSED: &str = "Trade refused.";
/// `TRADE_INFO_WAITING_FOR_TARGET`: the first confirmation, `{0}` the other side.
pub const WAITING: &str = "Waiting for {0}...";
/// `TRADE_SHOUTMESSAGE_ITEM_NOT_TRADABLE`: a listed item may not be traded (or no longer).
pub const NOT_TRADABLE: &str = "Item can't be traded.";
/// `INTERACTION_MESSAGE_NOT_ENOUGH_GOLD`: a side offers more gold than it carries.
pub const NOT_ENOUGH_GOLD: &str = "Not enough gold.";
/// `INFORMATION_MESSAGE_MAX_GOLD`: a side would end above the most gold a character carries.
pub const MAX_GOLD: &str = "Maximum amount of gold reached!";
/// `INTERACTION_MESSAGE_NOT_ENOUGH_PLACE`: a side has no room for what it would receive.
pub const NO_ROOM: &str = "Not enough space in inventory!";

/// `template` with `{0}`, `{1}`, ... replaced by `values` in order.
#[must_use]
pub fn with(template: &str, values: &[&str]) -> String {
    let mut text = template.to_owned();
    for (index, value) in values.iter().enumerate() {
        text = text.replace(&format!("{{{index}}}"), value);
    }
    text
}

/// `info <text>` to `player`.
pub fn info(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    ctx.send(player, &Info::new(text));
}

/// `modal 0 <text>` to `player`: a message box with a cancel button.
///
/// Source: reference server, `SendModal(..., ModalType.Cancel)` (`Cancel` = 0).
pub fn modal(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    ctx.send(
        player,
        &Modal {
            kind: 0,
            message: ChatText::new(text),
        },
    );
}

/// `msg 0 <text>` to `player`: a line in the middle of the screen.
pub fn shout(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    ctx.send(
        player,
        &ScreenMessage {
            kind: MessageKind::Middle,
            message: ChatText::new(text),
        },
    );
}

/// `say 1 <player> <colour> <text>` to `player`: a line in its own chat.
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
