//! Emotes (`docs/spec/world/emotes.md`): the client's `guri 10 1 <user> <emote>` plays the emote's effect on the
//! player or one of its mates, for its whole map. Presence owns `guri`; its other kinds have no handler yet and are
//! ignored.

use crate::visibility::is_seen;
use game_api::{Audience, Ctx, PacketError, PlayerKey};
use packets::chat::Guri;
use packets::entity::EntityRef;
use packets::monsters::EntityEffect;

/// The effect an emote plays: emotes 973 to 999 are effects 5072 to 5098, emote 1000 is 5116 and emotes 9000 to 9028
/// are 5117 to 5145; any other number is no emote.
///
/// Source: reference server, the emote guri handler (`+ 4099`, `+ 4116`, `- 3883`).
#[must_use]
pub fn emote_effect(emote: i64) -> Option<u32> {
    let effect = match emote {
        973..=999 => emote + 4099,
        1000 => emote + 4116,
        9000..=9028 => emote - 3883,
        _ => return None,
    };
    u32::try_from(effect).ok()
}

/// `guri <kind> …`: an emote (kind 10) plays its effect ([`emote_effect`]) on its user, the player itself or one of
/// its mates on its map, as `eff` to the whole map. An invisible game master's emote, an unknown emote or user, and
/// every other kind do nothing.
///
/// Source: reference server, the guri handler (nothing while invisible) and its emote handler (the effect on the
/// player, or on its mate of that ID, to the map but the players who block emotes); the owner's play test 6
/// (2026-12-06: `guri 10 1 3 984` showed nothing).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `guri`.
pub fn request(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: Guri<'_> = game_api::decode(line)?;
    if packet.kind != Guri::EMOTE {
        return Ok(());
    }
    let (Some(user), Some(effect)) = (packet.user, packet.data.and_then(emote_effect)) else {
        return Ok(());
    };
    let Some(p) = ctx.player(player) else {
        return Ok(());
    };
    let Some(instance) = p.instance().filter(|_| is_seen(p)) else {
        return Ok(());
    };
    let entity = if user == p.character().get() {
        EntityRef::player(p.character())
    } else {
        let mate = ctx
            .world()
            .mates(instance)
            .find(|(_, mate)| mate.owner() == player && u64::from(mate.client_id().get()) == user);
        let Some((_, mate)) = mate else {
            return Ok(());
        };
        EntityRef::npc(mate.client_id().get())
    };
    ctx.broadcast(Audience::Map(instance), &EntityEffect { entity, effect });
    Ok(())
}
