//! Whispers (`/Name text`): the sender's checks here, the receiver's in the realm (on every channel), the echo only
//! when the whisper went.

use crate::Reads;
use crate::messages::{self, chat, line, refused_when_muted};
use game_api::realm::{ChatAnswer, ChatRequest, RealmRequest, WhisperRefusal};
use game_api::{Ctx, PacketError, PlayerKey, Role};
use packets::chat::{ChatColor, ChatText, Speak, SpeakType};
use packets::entity::EntityRef;

/// The receiver's name and the text of a whisper's body (`Name text`, `^` a space): `None` without a name, or without
/// text (D160: an empty whisper is refused).
#[must_use]
pub fn split(body: &str) -> Option<(&str, &str)> {
    let body = body.trim_start_matches([' ', '^']);
    let (name, text) = body.split_once([' ', '^'])?;
    let text = text.trim_start_matches([' ', '^']);
    (!name.is_empty() && !text.is_empty()).then_some((name, text))
}

/// `/<Name> <text>` (the client glues the `/` to the name, D159): to oneself dropped; the text cut to `[chat]
/// whisper_max_chars` (60) and trimmed, an empty one dropped; a muted sender gets the mute's line; else to the realm,
/// which finds the receiver without case on every channel and checks it there.
///
/// Source: reference servers, the whisper packet handler (a body under 2 characters dropped; the first word the
/// name; the rest cut to 60 and trimmed; oneself dropped); D160 (the empty whisper refused and the mute checked, both
/// defects of the references).
///
/// # Errors
/// [`PacketError::NotNow`] when the line has no `/` body.
pub fn whisper(ctx: &mut Ctx<'_>, player: PlayerKey, raw: &str) -> Result<(), PacketError> {
    let Some(body) = game_api::glued_body(raw, b'/') else {
        return Err(PacketError::NotNow);
    };
    let Some((name, text)) = split(body) else {
        return Ok(());
    };
    let view = ctx.view::<Reads>();
    let Some(text) = line(text, view.social_rules().chat().whisper_max_chars) else {
        return Ok(());
    };
    let Some(p) = ctx.player(player) else {
        return Ok(());
    };
    if p.name.eq_ignore_ascii_case(name) {
        return Ok(());
    }
    let (from, gm) = (p.character(), p.role() >= Role::GameMaster);
    if refused_when_muted(ctx, player) {
        return Ok(());
    }
    ctx.realm(RealmRequest::Chat(ChatRequest::Whisper {
        from,
        gm,
        to: name.into(),
        text: text.into_boxed_str(),
    }));
    Ok(())
}

/// A whisper's outcome: refused, the sender is told in red; sent, the sender sees its echo (`spk … 5`), and the
/// receiver's channel in red when it is another; the receiver gets `spk … <5 | 15 for a game master>` with the
/// sender's channel after the text when it is another.
///
/// Source: reference servers, the whisper handlers (the echo `spk 1 <id> 5 <name> <text>`; the cross-channel notice
/// in red; the receiver's line with ` <Channel: N>` only across channels).
pub fn answered(ctx: &mut Ctx<'_>, answer: &ChatAnswer) {
    match answer {
        ChatAnswer::WhisperRefused { sender, why } => {
            let Some(player) = ctx.world().player_by_character(*sender) else {
                return;
            };
            let text = match why {
                WhisperRefusal::Offline => messages::NOT_CONNECTED,
                WhisperRefusal::Blocked => messages::WHISPER_BLOCKED,
                WhisperRefusal::Blacklisted => messages::BLOCKING,
            };
            chat(ctx, player, ChatColor::RED, text);
        }
        ChatAnswer::WhisperSent {
            sender,
            to,
            channel,
            text,
        } => {
            let Some(player) = ctx.world().player_by_character(*sender) else {
                return;
            };
            let Some(name) = ctx.player(player).map(|p| p.name.clone()) else {
                return;
            };
            ctx.send(
                player,
                &Speak {
                    sender: EntityRef::player(*sender),
                    speak_type: SpeakType::Player,
                    name: &name,
                    message: ChatText::new(text),
                },
            );
            if let Some(channel) = channel {
                chat(ctx, player, ChatColor::RED, &messages::whisper_sent(to, channel.get()));
            }
        }
        ChatAnswer::Whisper {
            receiver,
            from,
            name,
            gm,
            channel,
            text,
        } => {
            let Some(player) = ctx.world().player_by_character(*receiver) else {
                return;
            };
            let text = match channel {
                Some(channel) => format!("{text} <{}: {}>", messages::CHANNEL, channel.get()),
                None => text.to_string(),
            };
            ctx.send(
                player,
                &Speak {
                    sender: EntityRef::player(*from),
                    speak_type: if *gm { SpeakType::GameMaster } else { SpeakType::Player },
                    name,
                    message: ChatText::new(&text),
                },
            );
        }
        ChatAnswer::Shout { .. } => {}
    }
}
