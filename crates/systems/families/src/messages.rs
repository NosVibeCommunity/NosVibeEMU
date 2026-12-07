//! What the family windows tell the player, in English (the server's translations are not built), and the small
//! senders every module uses.
//!
//! Source of the texts: reference servers, their English game dialog texts where one exists (the key is named on
//! each); the rest are ours, in the same words (`docs/spec/families/families.md` §9).

use game_api::realm::families::{Authority, FamilyNotice, FamilyRefusal};
use game_api::{Ctx, PlayerKey};
use packets::chat::{ChatColor, ChatText, MessageKind, ScreenMessage, Speech};
use packets::entity::EntityRef;
use packets::ui::Info;

/// `MUTE_SHOUTMESSAGE_YOU_ARE_MUTED`: a muted player's family line.
pub const MUTED: &str = "You are muted.";

/// Ours: founding needs a whole party (`[create] party_size`).
pub const PARTY: &str = "You need a party of three to found a family.";
/// Ours: an adventurer of the party.
pub const ADVENTURER: &str = "Every founder must have chosen a profession.";
/// Ours: a party member away from Mimi Mentor.
pub const NOT_NEAR: &str = "Every party member must stand near the Mimi Mentor.";
/// `INTERACTION_MESSAGE_NOT_ENOUGH_GOLD` (the shops' and the upgrades' words).
pub const NO_GOLD: &str = "Not enough gold.";
/// Ours: a name the rule refuses (`[create] name_min_chars`, `name_max_chars`; letters, digits, `_`, `-`, `*`).
pub const BAD_NAME: &str = "The family name must be 3 to 20 letters, digits, _, - or *.";
/// The inventory's and the shops' words for no room.
pub const INVENTORY_FULL: &str = "Not enough space in inventory!";
/// Ours: an item the warehouse does not take.
pub const NOT_STORABLE: &str = "This item cannot be put in the family warehouse.";
/// Ours: the quote of the day below `[texts] today_min_level`.
pub const TODAY_LEVEL: &str = "Your level is too low to write the message of the day.";
/// Ours: a durable answer still waits for its save.
pub const BUSY: &str = "Please wait: your last action is being saved.";
/// Ours: the warehouse window was closed before its action was stored.
pub const STASH_CLOSED: &str = "The family warehouse is closed.";

/// Ours: a withdrawal beyond what one inventory slot holds.
#[must_use]
pub fn too_many(stack: u16) -> String {
    format!("You can take at most {stack} of this item at once.")
}

/// Ours: the faction egg is a seam until the factions (Act 4).
pub const NO_FACTION_CHANGE: &str = "The family's faction cannot be changed yet.";

/// Ours: `%Familyleave`'s question (`qna #gleave`).
pub const ASK_LEAVE: &str = "Do you really want to leave the family?";
/// Ours: the disband's question (`qna #glrm^1`).
pub const ASK_DISBAND: &str = "Do you really want to disband the family?";

/// Ours: a head's question before it hands the family over (`qna #fmg^0^<id>^1`).
#[must_use]
pub fn ask_head(name: &str) -> String {
    format!("Do you really want to make {name} the head of the family?")
}

/// Ours: an invitation's first question.
#[must_use]
pub fn invited(inviter: &str, family: &str) -> String {
    format!("{inviter} invites you to join the family {family}.")
}

/// Ours: an invitation's second question.
pub const ASK_JOIN: &str = "Do you really want to join this family?";

/// Ours: a member's login line to the others (research 2 §1.4: "X (rank) logged in").
#[must_use]
pub fn connection(name: &str, authority: Authority, online: bool) -> String {
    if online {
        format!("{name} ({}) has logged in.", authority.name())
    } else {
        format!("{name} ({}) has logged out.", authority.name())
    }
}

/// The notice shown at entry (`info <header><notice>`).
#[must_use]
pub fn notice_at_entry(notice: &str) -> String {
    format!("--- Family notice --- {notice}")
}

/// A family shout (`msg 0`), its sender named.
#[must_use]
pub fn shout(name: &str, text: &str) -> String {
    format!("<Family> {name}: {text}")
}

/// A family line on the sender's channel (`say 1 -1 6`, with its `spk 1 <id> 1`): `[name]:text`.
///
/// Source: reference servers, the family chat on the sender's channel (the blue line without a speaker, beside the
/// speech bubble); plan §Chat.
#[must_use]
pub fn chat_here(name: &str, text: &str) -> String {
    format!("[{name}]:{text}")
}

/// A family line from another channel (`say 1 -1 6`): `<Channel: N>[name]:text`.
///
/// Source: reference servers, the family chat on other channels (`<` + the `INFORMATION_CHANNEL` text + `: N>`;
/// research 2 §1.4); plan §Chat.
#[must_use]
pub fn chat_across(channel: u8, name: &str, text: &str) -> String {
    format!("<Channel: {channel}>[{name}]:{text}")
}

/// A `%Familymembers` line.
#[must_use]
pub fn member_line(name: &str, authority: Authority, online: bool) -> String {
    let state = if online { "online" } else { "offline" };
    format!("{name} ({}) - {state}", authority.name())
}

/// A refusal's text.
#[must_use]
pub const fn refusal(why: &FamilyRefusal) -> &'static str {
    match why {
        FamilyRefusal::NoFamily => "You are not in a family.",
        FamilyRefusal::InFamily => "This character is already in a family.",
        FamilyRefusal::MemberInFamily => "A member of your party is already in a family.",
        FamilyRefusal::NotAllowed => "You do not have the right to do this.",
        FamilyRefusal::NameTaken => "This family name is already taken.",
        FamilyRefusal::NotFound => "This character could not be found.",
        FamilyRefusal::Cooldown => "A family was left too recently to join another one.",
        FamilyRefusal::Full => "The family is full.",
        FamilyRefusal::Blocked => "This player is blocking family invitations.",
        FamilyRefusal::Blacklisted => "A blacklist is between you and this player.",
        FamilyRefusal::TooManyDeputies => "The family already has the most deputies.",
        FamilyRefusal::HeadCannotLeave => "The head of the family cannot leave it.",
        FamilyRefusal::WarehouseNotEmpty => "Empty the family warehouse before disbanding the family.",
        FamilyRefusal::TodayDone => "You have already written today's message.",
        FamilyRefusal::UpgradeOwned => "The family already has this upgrade.",
        FamilyRefusal::LevelTooLow => "The family's level is too low for this upgrade.",
        FamilyRefusal::UpgradeMissing => "The family needs the upgrade before this one.",
        FamilyRefusal::NoWarehouse => "The family has no warehouse.",
        FamilyRefusal::StashSlot => "This does not fit in the family warehouse.",
        FamilyRefusal::Busy => "The family is busy. Please try again.",
    }
}

/// A notice's text.
#[must_use]
pub fn notice(notice: &FamilyNotice) -> String {
    match notice {
        FamilyNotice::Founded { name } => format!("The family {name} has been founded!"),
        FamilyNotice::Disbanded => "The family has been disbanded.".to_owned(),
        FamilyNotice::Joined { name } => format!("{name} has joined the family."),
        FamilyNotice::Left { name } => format!("{name} has left the family."),
        FamilyNotice::Dismissed { name } => format!("{name} has been dismissed from the family."),
        FamilyNotice::InviteRefused { name } => format!("{name} refused the family invitation."),
        FamilyNotice::InviteSent { name } => format!("A family invitation was sent to {name}."),
        FamilyNotice::RankChanged { name, authority } => format!("{name} is now {}.", authority.name()),
        FamilyNotice::RightsChanged => "The family's rights have changed.".to_owned(),
        FamilyNotice::NoticeChanged => "The family notice has changed.".to_owned(),
        FamilyNotice::LevelUp { level } => format!("The family has reached level {level}!"),
        FamilyNotice::UpgradeBought { .. } => "The family has a new upgrade!".to_owned(),
        FamilyNotice::TodayWritten => "Your message of the day has been written.".to_owned(),
    }
}

/// `info <text>` to `player`.
pub fn info(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    ctx.send(player, &Info::new(text));
}

/// `msg 0 <text>` to `player`: in the middle of its screen.
pub fn middle(ctx: &mut Ctx<'_>, player: PlayerKey, text: &str) {
    ctx.send(
        player,
        &ScreenMessage {
            kind: MessageKind::Middle,
            message: ChatText::new(text),
        },
    );
}

/// `say 1 <player> <color> <text>` to `player`: a line in its chat, itself the speaker.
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
