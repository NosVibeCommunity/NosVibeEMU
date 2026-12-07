//! The windows an NPC's dialog opens (D133; `docs/spec/npcs/windows.md`).

use crate::Reads;
use game_api::{Ctx, Event, NpcKey, NpcRunCall, OpenWindow, PacketError, PlayerKey, WindowKind};
use packets::npcs::{self, window_code};

/// Opens the window `code` of `npc` for `player`: recorded on the player (it replaces the one open), then `wopen
/// <code> 0`. The requests the window allows (an upgrade, a craft) check it, with the NPC still in reach, at use.
///
/// Source: reference server, the window packet (`wopen <type> 0`).
pub fn open(ctx: &mut Ctx<'_>, player: PlayerKey, npc: NpcKey, code: u8) {
    let version = ctx.view::<Reads>().version();
    let Some(p) = ctx.player_mut(player) else {
        return;
    };
    p.open_window(OpenWindow {
        window: WindowKind::Npc { code },
        npc: Some(npc),
        version,
        shown: None,
    });
    ctx.send(player, &npcs::OpenWindow { code, data: 0 });
}

/// `n_run 2 <arg> 2 <npc>`: the equipment upgrade window (`wopen 1`).
///
/// Source: reference server, the upgrade NPC run handler.
///
/// # Errors
/// [`PacketError::NotNow`] without an NPC (the npcs system always gives one: the kind needs it).
pub fn upgrade(ctx: &mut Ctx<'_>, player: PlayerKey, call: NpcRunCall) -> Result<(), PacketError> {
    open(ctx, player, call.npc.ok_or(PacketError::NotNow)?, window_code::UPGRADE);
    Ok(())
}

/// `n_run 10 <arg> 2 <npc>`: the jewellery (cellon) window (`wopen 3`).
///
/// Source: reference server, the jewellery run handler.
///
/// # Errors
/// As [`upgrade`].
pub fn jewellery(ctx: &mut Ctx<'_>, player: PlayerKey, call: NpcRunCall) -> Result<(), PacketError> {
    open(
        ctx,
        player,
        call.npc.ok_or(PacketError::NotNow)?,
        window_code::JEWELLERY,
    );
    Ok(())
}

/// `n_run 12 <code> 2 <npc>`: the window its argument names (`wopen <code>`: 7 rarity, 8 sum, 9 specialist upgrade,
/// 41 perfection, ...). Only a button of the NPC's dialog gets here (the npcs system checked `n_run 12 <code>`): not
/// the reference's any window the client names.
///
/// Source: reference server, the open-window run handler (`wopen <argument>`).
///
/// # Errors
/// As [`upgrade`]; [`PacketError::NotNow`] for an argument no window code is.
pub fn named(ctx: &mut Ctx<'_>, player: PlayerKey, call: NpcRunCall) -> Result<(), PacketError> {
    let code = u8::try_from(call.arg).map_err(|_| PacketError::NotNow)?;
    open(ctx, player, call.npc.ok_or(PacketError::NotNow)?, code);
    Ok(())
}

/// On `LeftMap`: the window open closes (D133: its NPC is on the map left).
pub fn close_on_leaving(ctx: &mut Ctx<'_>, event: &Event) {
    let Event::LeftMap { player, .. } = *event else {
        return;
    };
    if let Some(p) = ctx.player_mut(player) {
        p.close_window();
    }
}
