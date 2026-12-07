//! What chat tells players, in English (the server's translations are not built), and the text rules every channel
//! shares: a line read as typed (`^` is a space), cut to a number of characters, then trimmed; the mute's line.
//!
//! Source of every text: reference servers, their English game dialog texts (the key is named on each).

use game_api::{Audience, Ctx, PlayerKey};
use packets::chat::{ChatColor, ChatText, MessageKind, ScreenMessage, Speech};
use packets::entity::EntityRef;

/// `INFORMATION_MESSAGE_USER_NOT_CONNECTED`.
pub const NOT_CONNECTED: &str = "User is not connected.";

/// `INFORMATION_CHATMESSAGE_USER_WHISPER_BLOCKED`.
pub const WHISPER_BLOCKED: &str = "User has blocked private messages!";

/// `BLACKLIST_INFO_BLOCKING` (what the reference servers tell a whisper's sender the receiver blacklists).
pub const BLOCKING: &str = "This player is on your blacklist.";

/// `INFORMATION_CHANNEL`: the word of a whisper's channel suffix (`<Channel: 2>`).
pub const CHANNEL: &str = "Channel";

/// `SPEAKER_NAME`: a speaker line's header (`<Speaker>`).
pub const SPEAKER: &str = "Speaker";

/// `ADMIN_BROADCAST_CHATMESSAGE_SENDER`: a game master's shout's sender (`(Administrator):`).
pub const ADMINISTRATOR: &str = "Administrator";

/// `INFORMATION_CHATMESSAGE_USER_NOT_HERO`.
pub const NOT_HERO: &str = "You are not eligible to use this.";

/// `MUTE_MESSAGE_MALE`: what a muted man says to his map instead.
pub const MUTED_MALE: &str = "I was a very naughty boy so I got punished!";

/// `MUTE_MESSAGE_FEMALE`.
pub const MUTED_FEMALE: &str = "I was a very naughty girl so I got punished!";

/// `MUTE_SHOUTMESSAGE_YOU_ARE_MUTED`: told to a player a game master mutes.
pub const YOU_ARE_MUTED: &str = "You are muted.";

/// `INFORMATION_CHATMESSAGE_USER_WHISPER_SENT` (`{0}` the receiver, `{1}` its channel).
#[must_use]
pub fn whisper_sent(name: &str, channel: u8) -> String {
    format!("Sent to '{name}' on channel {channel}.")
}

/// `MUTE_CHATMESSAGE_TIME_LEFT` (`hh:mm:ss`).
#[must_use]
pub fn time_left(micros: i64) -> String {
    let seconds = micros.max(0) / 1_000_000;
    format!(
        "Remaining punishment duration: {:02}:{:02}:{:02}",
        seconds / 3600,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// A player's text as typed (`^` is a space), cut to `max` characters, then trimmed; `None` when nothing is left.
///
/// Source: reference servers, the say handler (cut to 60, then trimmed; empty dropped) and the other chat handlers'
/// cuts (D160: every channel cuts).
#[must_use]
pub fn line(raw: &str, max: u16) -> Option<String> {
    let cut: String = ChatText::new(raw).chars().take(usize::from(max)).collect();
    let trimmed = cut.trim();
    (!trimmed.is_empty()).then(|| trimmed.to_owned())
}

/// A chat line in a colour to one player, the player itself as the speaker.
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

/// When `player` is muted (`game_api::Ctx::is_muted`, D160): its map hears it say it was punished, and it is told
/// how long it has left; `true`. `false` when it may chat.
///
/// Source: reference servers, the mute message (`say 1 <id> 1 <MUTE_MESSAGE_*>` to the map, then the time left in red
/// to the player).
pub fn refused_when_muted(ctx: &mut Ctx<'_>, player: PlayerKey) -> bool {
    if !ctx.is_muted(player) {
        return false;
    }
    let now = ctx.wall_now();
    let Some(p) = ctx.player(player) else {
        return true;
    };
    let left = p
        .progress()
        .social()
        .muted_until
        .map_or(0, |until| until.0.saturating_sub(now.0));
    let said = if p.appearance.gender == ids::Gender::Female {
        MUTED_FEMALE
    } else {
        MUTED_MALE
    };
    let line = Speech {
        speaker: EntityRef::player(p.character()).into(),
        color: ChatColor::PLAYER_SAY,
        message: ChatText::new(said),
    };
    let audience = p.instance().map_or(Audience::Player(player), Audience::Map);
    ctx.broadcast(audience, &line);
    chat(ctx, player, ChatColor::RED, &time_left(left));
    true
}
