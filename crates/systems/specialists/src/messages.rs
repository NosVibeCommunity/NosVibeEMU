//! What the player is told, in English (the server's translations are not built: `docs/spec/world/portals.md`).
//!
//! Source of every text: reference server, its English game dialog texts (the key is named on each).

use core::fmt::Write as _;
use game_api::{Ctx, PlayerKey};
use packets::chat::{ChatColor, ChatText, MessageKind, ScreenMessage, Speech};
use packets::entity::EntityRef;

/// `sl` without a card worn (`INFORMATION_SHOUTMESSAGE_NO_SPECIALIST_CARD`), in the middle of the screen.
pub const NO_CARD: &str = "You are not wearing a Specialist Card!";

/// A debuff held (`SPECIALIST_SHOUTMESSAGE_NO_REMOVE_DEBUFFS`), in the middle of the screen.
pub const DEBUFF: &str = "You can't remove the Specialist Card because of a negative effect.";

/// Morphed by something else (`ITEM_MESSAGE_CANT_USE`), in the chat in yellow.
pub const CANT_USE: &str = "You can't use this item.";

/// A skill still cooling down at `sl 1` (`SKILL_SHOUTMESSAGE_SKILLS_IN_LOADING`), in the middle of the screen.
pub const SKILLS_LOADING: &str = "You need to wait until all cooldowns finish!";

/// The reputation below the card's (`INFORMATION_CHATMESSAGE_NOT_ENOUGH_REPUT`), in the middle of the screen.
pub const LOW_REPUTATION: &str = "Not enough reputation!";

/// A fairy of another element (`ITEM_SHOUTMESSAGE_FAIRY_WRONG_ELEMENT`), in the middle of the screen.
pub const FAIRY_ELEMENT: &str = "The fairy element is different than the SP element!";

/// The cooldown over (`SPECIALIST_CHATMESSAGE_TRANSFORM_DISAPPEAR`), in the chat in yellow.
pub const COOLDOWN_OVER: &str = "Specialist transformation cooldown finished.";

/// Both pools empty (`SPECIALIST_SHOUTMESSAGE_NO_POINTS`), in the middle of the screen.
pub const NO_POINTS: &str = "You have no SP points left! You can't transform now!";

/// `sl 10` untransformed (`SPECIALIST_SHOUTMESSAGE_USE_NEEDED`), in the middle of the screen.
pub const USE_NEEDED: &str = "You need to be transformed into a Specialist to do this!";

/// Points spent with `sl 10` (`INFORMATION_SHOUTMESSAGE_SP_POINTS_SET`), in the middle of the screen.
pub const POINTS_SET: &str = "Points set.";

/// Transforming with a destroyed card (D138; the reference's `ITEM_SHOUTMESSAGE_CANT_WEAR_SP_DESTROYED`, as it refuses
/// to wear one), in the middle of the screen.
pub const CARD_DESTROYED: &str = "You can't wear destroyed Specialist Card.";

/// A short text written on the stack: a message with a number, sent without allocating (turning back is on the
/// transform bench's path).
pub struct Text {
    bytes: [u8; 96],
    len: usize,
}

impl Text {
    /// The text written by `write` (cut at 96 bytes, never inside a character: the texts here are ASCII).
    pub fn of(write: impl FnOnce(&mut Self) -> core::fmt::Result) -> Self {
        let mut text = Self { bytes: [0; 96], len: 0 };
        let _ = write(&mut text);
        text
    }

    /// The text.
    #[must_use]
    pub fn as_str(&self) -> &str {
        core::str::from_utf8(self.bytes.get(..self.len).unwrap_or_default()).unwrap_or_default()
    }
}

impl core::fmt::Write for Text {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let end = (self.len + s.len()).min(self.bytes.len());
        let take = end - self.len;
        if let (Some(to), Some(from)) = (self.bytes.get_mut(self.len..end), s.as_bytes().get(..take)) {
            to.copy_from_slice(from);
        }
        self.len = end;
        Ok(())
    }
}

/// The cooldown at `sl 0` or `sl 1` (`SPECIALIST_SHOUTMESSAGE_IN_COOLDOWN`), in the middle of the screen.
#[must_use]
pub fn in_cooldown(seconds: u64) -> Text {
    Text::of(|t| write!(t, "Specialist Card is in cooldown - {seconds} second(s)."))
}

/// The cooldown after turning back (`INFORMATION_CHATMESSAGE_SP_STAY_TIME`), in the chat in red.
#[must_use]
pub fn stay_time(seconds: u64) -> Text {
    Text::of(|t| write!(t, "Specialist transformation in cooldown: {seconds} sec."))
}

/// A message in the middle of the screen (`msg 0`).
pub fn middle(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    let line = ScreenMessage {
        kind: MessageKind::Middle,
        message: ChatText::new(text),
    };
    ctx.send(player, &line);
}

/// A chat line in `color`, said by the player itself (the reference server's information line: `say`).
pub fn say(ctx: &mut Ctx<'_>, player: PlayerKey, color: ChatColor, text: &str) {
    let Some(character) = ctx.player(player).map(game_api::Player::character) else {
        return;
    };
    let line = Speech {
        speaker: EntityRef::player(character).into(),
        color,
        message: ChatText::new(text),
    };
    ctx.send(player, &line);
}
