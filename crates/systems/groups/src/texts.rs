//! The groups' lines, in English (reference server, the game dialog keys named on each), and how they are sent.

use game_api::{Ctx, PlayerKey};
use packets::chat::{ChatColor, ChatText, MessageKind, ScreenMessage, Speech};
use packets::entity::EntityRef;
use packets::ui::Info;

/// `GROUP_DIALOG_INVITED_YOU`: the invitation's dialog, `{0}` the inviter.
pub const INVITED_YOU: &str = "Player {0} has sent you a group request.";
/// `GROUP_INFO_REQUEST`: to the inviter, `{0}` the invited.
pub const REQUEST_SENT: &str = "Group request sent to player {0}.";
/// `GROUP_INFO_FULL`.
pub const FULL: &str = "Group is full.";
/// `GROUP_INFO_ALREADY_IN_GROUP`: both are in groups.
pub const ALREADY_IN_GROUP: &str = "You are already in a group!";
/// `GROUP_INFO_BLOCKED`: the invited blocks group invitations (`gop 5`).
pub const BLOCKS_INVITES: &str = "The player blocks group invites.";
/// `BLACKLIST_INFO_BLOCKING`: the player blacklisted the other.
pub const BLACKLIST_BLOCKING: &str = "This player is on your blacklist.";
/// `BLACKLIST_INFO_BLOCKED`: the other blacklisted the player.
pub const BLACKLIST_BLOCKED: &str = "You have been blocked.";
/// `GROUP_INFO_ADMIN`: to the inviter of a new group.
pub const LEADER_NOW: &str = "You are the group leader now!";
/// `GROUP_INFO_JOIN`: to the member who joined, `{0}` the leader.
pub const JOINED: &str = "You joined the group of player {0}!";
/// `GROUP_INFO_LEFT`.
pub const LEFT: &str = "You left the group.";
/// `GROUP_SHOUTMESSAGE_CLOSED`: to the last member of a disbanded group.
pub const DISBANDED: &str = "Group disbanded.";
/// `GROUP_INFO_NEW_LEADER`.
pub const NEW_LEADER: &str = "You are the new group leader!";
/// `GROUP_CHATMESSAGE_REQUEST_REFUSED`: to the inviter, `{0}` the one who declined.
pub const REFUSED: &str = "{0} refused your group request.";
/// `GROUP_SHOUTMESSAGE_YOU_ARE_NOT_LEADER`.
pub const NOT_LEADER: &str = "You are not the group leader!";
/// `GROUP_SHOUTMESSAGE_SHARING`: the share mode is now `Everyone`.
pub const SHARING_EVERYONE: &str = "Loot sharing: everyone";
/// `GROUP_SHOUTMESSAGE_SHARING_BY_ORDER`: the share mode is now `ByOrder`.
pub const SHARING_BY_ORDER: &str = "Loot sharing: by order";
/// `MUTE_SHOUTMESSAGE_YOU_ARE_MUTED`: a muted player's chat line.
pub const MUTED: &str = "You are muted.";

/// `template` with its `{0}` replaced by `value`.
#[must_use]
pub fn with(template: &str, value: &str) -> String {
    template.replace("{0}", value)
}

/// `info <text>` to `player`.
pub fn info(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    ctx.send(player, &Info::new(text));
}

/// `msg 0 <text>` to `player`.
pub fn shout(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    ctx.send(
        player,
        &ScreenMessage {
            kind: MessageKind::Middle,
            message: ChatText::new(text),
        },
    );
}

/// `say 1 <player> 10 <text>` to `player`: a yellow line in its chat.
pub fn yellow(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    ctx.send(
        player,
        &Speech {
            speaker: EntityRef::player(character).into(),
            color: ChatColor::YELLOW,
            message: ChatText::new(text),
        },
    );
}
