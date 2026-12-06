//! `npc_req`: talking to an NPC (D131, D132; `docs/spec/npcs/dialogs.md` §2).

use game_api::{Ctx, Event, PacketError, PlayerKey};
use packets::monsters::NpcTag;
use packets::npcs::{NpcDialog, TalkRequest};

/// `npc_req <entity kind> <id>`: an NPC of the player's map instance within reach (`Ctx::npc_at_hand`) answers
/// `npc_req 2 <id> <dialog>` with the dialog it shows (`Ctx::npc_dialog_id`: its placement's), and
/// [`Event::NpcTalked`] follows. An NPC without a dialog says nothing. A player's shop (`npc_req 1 …`) is Phase 8's:
/// ignored, as every other entity kind.
///
/// Source: reference server, the `npc_req` handler (a player's shop; then the NPC of the map by its ID, its dialog,
/// the talk quests) and the NPC dialog packet; the reach is ours (D132: the reference checks none). The reference's
/// special NPCs (miniland owner, cannons, mining, on-map teleports, miniland producers) are later phases.
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `npc_req`; [`PacketError::NotNow`] for an NPC not at hand.
pub fn request(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: TalkRequest = game_api::decode(line)?;
    if packet.entity_kind != TalkRequest::NPC {
        return Ok(());
    }
    let npc = ctx.npc_at_hand(player, packet.id).map_err(|_| PacketError::NotNow)?;
    let Some(dialog) = ctx.npc_dialog_id(player, npc) else {
        return Ok(());
    };
    let Some(id) = ctx.npc(npc).map(|npc| npc.client_id().get()) else {
        return Ok(());
    };
    ctx.send(
        player,
        &NpcDialog {
            kind: NpcTag,
            id,
            dialog,
        },
    );
    ctx.emit(Event::NpcTalked { player, npc });
    Ok(())
}
