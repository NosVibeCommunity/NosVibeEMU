//! Chat (task 8.3, D159, D160; `docs/spec/chat/chat.md`): what players say and where it goes.
//!
//! - [`map`]: map chat (`say`), to the player's map instance and to the maps `world.toml` links for chat
//!   (`[[chat_links]]`, with their colours).
//! - [`whisper`]: `/Name text`, found by name through the realm on every channel, checked on the receiver's side
//!   before the sender sees its echo.
//! - [`speaker`]: the speaker item (`u_i` → `guri 10 3 1`, the client's `guri 4` with the text), the item speaker
//!   (`sayitemt`), and hero chat (`hero`), shouted through the realm to everyone who takes them.
//! - [`commands`]: `chat.shout` (`$shout`), `chat.mute` (`$mute`), `chat.unmute` (`$unmute`).
//! - [`messages`]: the texts and the mute line every player-authored channel shows.
//!
//! The mute is one rule (`game_api::Ctx::is_muted`), checked on every player-authored line: map, whisper, speaker, hero
//! here, friend chat in the friends system, group and family chat in theirs.

pub mod commands;
pub mod map;
pub mod messages;
pub mod speaker;
pub mod whisper;

use game_api::Registrar;
use game_api::realm::RealmAnswerKind;

/// The system's name in the registry.
pub const NAME: &str = "chat";

content::declare_reads!(
    /// What chat reads, every part at use: the lengths, the speakers and their cooldown and scope, and the chat links
    /// of the maps.
    pub struct Reads {
        SocialRules: ReadAtUse,   // lengths, speaker items, cooldown, scopes
        WorldSettings: ReadAtUse, // `[[chat_links]]`
    }
);

/// The item effect of a speaker (`usage.effect`).
///
/// Source: reference servers, the speaker item handler (magical items of effect 15).
pub const SPEAKER_EFFECT: i32 = 15;

/// The `guri` kind of the client's answer to the speaker's text box.
///
/// Source: reference servers, the interaction guri handler (effect ID 4).
pub const SPEAKER_GURI: u16 = 4;

/// Registers chat.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();
    r.packet("say", map::say);
    r.packet("/", whisper::whisper);
    r.packet("hero", speaker::hero);
    r.item_use(ids::ItemKind::Magical, SPEAKER_EFFECT, speaker::use_speaker);
    r.guri(SPEAKER_GURI, speaker::speak);
    r.realm_answer(RealmAnswerKind::Chat, answered);
    commands::register(r);
}

/// The realm's chat answers: a whisper's outcome for its sender, a whisper for its receiver, a shout for its receivers.
fn answered(ctx: &mut game_api::Ctx<'_>, answer: &game_api::realm::RealmAnswer) {
    use game_api::realm::{ChatAnswer, RealmAnswer};
    let RealmAnswer::Chat(answer) = answer else {
        return;
    };
    match answer {
        ChatAnswer::WhisperRefused { .. } | ChatAnswer::WhisperSent { .. } | ChatAnswer::Whisper { .. } => {
            whisper::answered(ctx, answer);
        }
        ChatAnswer::Shout { .. } => speaker::shouted(ctx, answer),
    }
}
