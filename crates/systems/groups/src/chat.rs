//! Group chat (`;text`, `groups.md` §6; D159, D160).

use crate::Reads;
use crate::texts::{self, MUTED};
use game_api::{Ctx, PacketError, PlayerKey};
use packets::chat::ChatText;
use packets::entity::EntityRef;
use packets::groups::{GROUP_SPEAK, GroupSpeak};

/// The text of a chat line as it is kept: spaces and `^` trimmed at both ends, then cut to `max_chars` characters
/// (a `^` counts as the space it is); `None` when nothing is left.
#[must_use]
pub fn cut(raw: &str, max_chars: u16) -> Option<&str> {
    let trimmed = raw.trim_matches([' ', '^']);
    let end = trimmed
        .char_indices()
        .nth(usize::from(max_chars))
        .map_or(trimmed.len(), |(at, _)| at);
    let kept = trimmed.get(..end)?.trim_end_matches([' ', '^']);
    (!kept.is_empty()).then_some(kept)
}

/// `;<text>`: a line to the player's group, the player included (`spk 1 <id> 3 <name> <text>`). Nothing outside a
/// group or for an empty line; a muted player is told (`msg 0`) and nothing is sent. The text is cut to
/// `[chat] group_max_chars` (the references do not cut it, nor check the mute: defects, D160).
///
/// Source: reference server, the group chat handler (the line to every member, sender included).
///
/// # Errors
/// [`PacketError::NotNow`] when the line does not start with `;` (the dispatcher gives it no other).
pub fn group_chat(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let body = game_api::glued_body(line, b';').ok_or(PacketError::NotNow)?;
    let Some(id) = ctx.world().social().groups.of(player) else {
        return Ok(());
    };
    let max = ctx.view::<Reads>().social_rules().chat().group_max_chars;
    let Some(text) = cut(body, max) else {
        return Ok(());
    };
    let Some((character, name, muted)) = ctx.player(player).map(|p| {
        (
            p.character(),
            p.name.clone(),
            p.progress().social().muted_until.is_some(),
        )
    }) else {
        return Ok(());
    };
    if muted {
        texts::shout(ctx, player, MUTED);
        return Ok(());
    }
    let members = ctx
        .world()
        .social()
        .groups
        .get(id)
        .map(|g| g.members.clone())
        .unwrap_or_default();
    let packet = GroupSpeak {
        speaker: EntityRef::player(character),
        kind: GROUP_SPEAK,
        name: &name,
        message: ChatText::new(text),
    };
    for member in members {
        ctx.send(member, &packet);
    }
    Ok(())
}
