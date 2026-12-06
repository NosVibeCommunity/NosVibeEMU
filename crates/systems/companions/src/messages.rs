//! What the owner is told about its partner's card and its pet's skill, in English (the server's translations are not
//! built).
//!
//! Source of every text: reference server, its English game dialog texts (the key is named on each).

use game_api::{Ctx, PlayerKey};
use packets::chat::{ChatText, MessageKind, ScreenMessage};
use packets::ui::Modal;

/// `PARTNER_MESSAGE_NO_SP_EQUIPPED`.
pub const NO_CARD: &str = "Your partner is not wearing a Specialist Card.";

/// `PARTNER_INFO_NO_PARTNER_IN_TEAM`.
pub const NO_PARTNER: &str = "You don't have a partner with you.";

/// `PARTNER_INFO_IS_WEARING_SP`.
pub const WEARING_CARD: &str = "Your partner is already wearing a Specialist Card!";

/// `PARTNER_INFO_LEVEL_IS_TOO_LOW`.
pub const LEVEL_TOO_LOW: &str = "Your partner level is too low!";

/// `PARTNER_INFO_NEED_AGILITY_POINTS`.
pub const NEED_AGILITY: &str = "Your partner needs more agility points!";

/// `PARTNER_INFO_SP_NEW_SKILL`.
pub const NEW_SKILL: &str = "Your partner has learned a new skill!";

/// `OPTIONS_SHOUTMESSAGE_PET_AUTO_RELIVE_ENABLED`.
pub const PET_AUTO_REVIVE_ON: &str = "After death your NosMate will be revived by Seeds of Power.";

/// `OPTIONS_SHOUTMESSAGE_PET_AUTO_RELIVE_DISABLED`.
pub const PET_AUTO_REVIVE_OFF: &str = "After death your NosMate will return to Miniland.";

/// `OPTIONS_SHOUTMESSAGE_PARTNER_AUTO_RELIVE_ENABLED`.
pub const PARTNER_AUTO_REVIVE_ON: &str = "After death your partner will be revived by Seeds of Power.";

/// `OPTIONS_SHOUTMESSAGE_PARTNER_AUTO_RELIVE_DISABLED`.
pub const PARTNER_AUTO_REVIVE_OFF: &str = "After death your partner will return to Miniland.";

/// `PARTNER_SHOUTMESSAGE_SP_IN_COOLDOWN`, in the middle of the screen.
#[must_use]
pub fn card_cooldown(seconds: u64) -> String {
    format!("Partner Specialist Card is in cooldown - {seconds} sec.")
}

/// `INFORMATION_CHATMESSAGE_PSP_STAY_TIME`, in the chat in red after turning back.
#[must_use]
pub fn stay_time(seconds: u32) -> String {
    format!("Partner Specialist transformation in cooldown: {seconds} sec.")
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

/// A message box closed with OK (`modal 1`).
pub fn modal(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    ctx.send(
        player,
        &Modal {
            kind: 1,
            message: ChatText::new(text),
        },
    );
}
