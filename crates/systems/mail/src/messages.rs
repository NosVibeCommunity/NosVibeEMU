//! What mail tells the player, in English (the server's translations are not built).
//!
//! Source of every text: reference servers, their English game dialog texts (the key is named on each), or ours where
//! no reference has one (said on each).

use game_api::realm::MailNotice;
use game_api::{Ctx, PlayerKey};
use ids::CharacterId;
use packets::chat::{ChatColor, ChatText, Speech};
use packets::entity::EntityRef;
use packets::ui::Info;

/// `INFORMATION_MESSAGE_USER_NOT_FOUND`.
pub const USER_NOT_FOUND: &str = "User not found!";

/// `NOTE_CHATMESSAGE_NEW_NOTE`: green, to the receiver of a note.
pub const NEW_NOTE: &str = "A new note has arrived!";

/// `MAIL_CHATMESSAGE_NEW_MAIL_RECEIVE`: green, to the receiver of a parcel that arrives.
pub const NEW_PARCEL: &str = "You got a parcel.";

/// `MAIL_CHATMESSAGE_YOU_HAVE_X_MAILS` (`{0}` the count): green, at the entry.
#[must_use]
pub fn parcels_waiting(count: usize) -> String {
    format!("You have {count} mail(s) in your inbox.")
}

/// Ours: a claim or a deletion while an earlier answer waits for its save (D141's busy line).
pub const BUSY: &str = "An earlier action is still being saved; try again.";

/// A line in the chat, from the player itself, sent at once.
pub fn chat(ctx: &mut Ctx<'_>, player: PlayerKey, color: ChatColor, text: &str) {
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    ctx.send_now(
        player,
        &Speech {
            speaker: EntityRef::player(character).into(),
            color,
            message: ChatText::new(text),
        },
    );
}

/// A notice for a character of the shard.
pub fn notice(ctx: &mut Ctx<'_>, to: CharacterId, notice: &MailNotice) {
    let Some(player) = ctx.world().player_by_character(to) else {
        return;
    };
    let text: String = match notice {
        MailNotice::NotFound => USER_NOT_FOUND.to_owned(),
        // Ours: the references drop these silently (no text), or have no such rule.
        MailNotice::ToSelf => "You cannot send a note to yourself.".to_owned(),
        MailNotice::Blacklisted => "You have been blocked.".to_owned(),
        MailNotice::InboxFull => "The receiver's inbox is full.".to_owned(),
        MailNotice::OutboxFull => "Your outbox is full.".to_owned(),
        MailNotice::Cooldown => "You can send a note only every few seconds.".to_owned(),
        MailNotice::Failed => "The note could not be sent; try again later.".to_owned(),
    };
    ctx.send(player, &Info::new(&text));
}
