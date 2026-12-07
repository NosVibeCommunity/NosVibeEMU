//! Map chat (`say`): a player's line to everyone on its map instance, and to the maps linked for chat.

use crate::Reads;
use crate::messages::{line, refused_when_muted};
use game_api::{Audience, Ctx, PacketError, PlayerKey};
use packets::chat::{ChatColor, ChatText, Say, Speech};
use packets::entity::EntityRef;

/// `say <text>`: cut to `[chat] say_max_chars` (60) and trimmed; nothing for an empty line or an invisible game master;
/// the mute's line for a muted player; else `say 1 <id> 0 <text>` to the rest of its map instance, and `say 1 <id>
/// <colour> <text>` to the base instance of each map `world.toml` links its map to for chat (`[[chat_links]]`). No
/// blacklist filters map chat (D160, owner question 7).
///
/// Source: reference servers, the say packet handler (empty, no map, invisible: dropped; muted: the mute message; cut
/// to 60 and trimmed) and the normal chat event (to the map instance but the sender, colour 0; NosVille's and
/// Cylloan's lines to each other in colours 30 and 31, here data).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `say`.
pub fn say(ctx: &mut Ctx<'_>, player: PlayerKey, raw: &str) -> Result<(), PacketError> {
    let packet: Say<'_> = game_api::decode(raw)?;
    let view = ctx.view::<Reads>();
    let Some(text) = line(packet.message.raw(), view.social_rules().chat().say_max_chars) else {
        return Ok(());
    };
    let Some(p) = ctx.player(player) else {
        return Ok(());
    };
    let (Some(at), false) = (p.location(), p.flags.invisible) else {
        return Ok(());
    };
    let (character, channel) = (p.character(), p.channel());
    if refused_when_muted(ctx, player) {
        return Ok(());
    }
    let mut speech = Speech {
        speaker: EntityRef::player(character).into(),
        color: ChatColor::WHITE,
        message: ChatText::new(&text),
    };
    ctx.broadcast(Audience::InstanceExcept(at.instance, player), &speech);
    for (map, color) in view.world().chat_links(at.map) {
        if let Some(instance) = ctx.world().base_instance(channel, map) {
            speech.color = ChatColor::new(color);
            ctx.broadcast(Audience::Instance(instance), &speech);
        }
    }
    Ok(())
}
