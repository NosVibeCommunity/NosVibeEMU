//! `n_run`: a dialog's button (D131, D134; `docs/spec/npcs/dialogs.md` §3).

use game_api::{Ctx, NpcRunCall, PacketError, PlayerKey};
use packets::npcs::DialogRun;

/// The entity kind an NPC's button writes (`n_run <kind> <arg> 2 <npc>`).
pub const NPC_ENTITY: u8 = 2;

/// `n_run <kind> <arg> [<entity kind> <id> [<confirmation>]]`: the handler registered for the kind runs
/// ([`game_api::Registrar::npc_run`]). A kind that comes from an NPC's dialog runs only when the line names an NPC
/// (entity kind 2) of the player's map within reach that offers `n_run <kind> <arg>`: a button of its dialog, or a
/// service tab of its shop's window (`Ctx::npc_offers_run`: the shop sign's services); the handler gets the NPC. A kind registered as not from a dialog (the mate window's `n_run 4`) runs as sent. An unknown kind,
/// or a request the NPC's dialog cannot send: nothing happens.
///
/// Source: reference server, the `n_run` handler (alive, a map, then the run type's handler) and its handler
/// container (one per run type, an unknown one logged); the dialog and reach checks are ours (D131, D132: the
/// reference checks neither, so its `n_run 12` opens any window the client names).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `n_run`; [`PacketError::NotNow`] for an unknown kind, an NPC
/// not at hand or a button its dialog lacks, a player in a trade (D166: no window opens during a trade; reference
/// server, the NPC handlers refuse in an exchange); the kind's handler's own errors.
pub fn request(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: DialogRun = game_api::decode(line)?;
    if ctx.player(player).is_some_and(|p| p.trade().is_some()) {
        return Err(PacketError::NotNow);
    }
    let needs_npc = ctx.npc_run_needs_npc(packet.run).ok_or(PacketError::NotNow)?;
    let npc = if needs_npc {
        let (Some(NPC_ENTITY), Some(id)) = (packet.entity_kind, packet.id) else {
            return Err(PacketError::NotNow);
        };
        let npc = ctx.npc_at_hand(player, id).map_err(|_| PacketError::NotNow)?;
        if !ctx.npc_offers_run(player, npc, i32::from(packet.run), packet.action) {
            return Err(PacketError::NotNow);
        }
        Some(npc)
    } else {
        None
    };
    let call = NpcRunCall {
        kind: packet.run,
        arg: packet.action,
        entity_kind: packet.entity_kind,
        id: packet.id,
        confirmation: packet.confirmation,
        npc,
    };
    ctx.dispatch_npc_run(player, call).unwrap_or(Err(PacketError::NotNow))
}
