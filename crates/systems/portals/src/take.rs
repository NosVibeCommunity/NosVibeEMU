//! Taking a portal: `preq` (`docs/spec/world/portals.md` §2).
//!
//! Source of every rule: reference server, portal request handler and portal trigger event, unless a rule names
//! another.

use crate::teleport;
use content::{CellPos, Destination, PortalDef};
use game_api::{Ctx, GameTime, PacketError, Player, PlayerKey, Request};
use ids::PortalType;
use packets::chat::{ChatColor, ChatText, Speech};
use packets::entity::EntityRef;
use packets::movement::TakePortal;
use rules::position::within_reach;

/// The chat line a player gets for a `preq` within the cooldown, in yellow.
///
/// Source: reference server, portal request handler (its English text of the "portal too early" chat message, sent as
/// an information line: `say`, colour 10); owner, 2026-12-04: as official.
pub const TOO_EARLY: &str = "You will be able to move shortly.";

/// `preq`: the player takes the portal it stands on or next to.
///
/// Refused, in this order: the player stands on no map; its last map change is less than the cooldown ago (answered
/// with [`TOO_EARLY`] in the chat, whether a portal is near or not); it is dead; no portal of its map is within reach;
/// the first portal within reach is of a type a player does not take, or is disabled. Only the cooldown is answered.
/// Otherwise the player goes where the portal leads: a fixed cell of another map or a random open cell of a map
/// through the engine's map change, a fixed cell of its own map at once (`tp`).
///
/// `preq 1` (confirmed) reads the same: no portal of this phase asks to confirm. The dialog form `#preq^1` reaches it
/// as `preq^1` (the dispatcher drops the `#`).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not a `preq`; [`PacketError::NotNow`] for every refusal above.
pub fn take_portal(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let _: TakePortal = game_api::decode(line)?;
    let view = ctx.view::<crate::Reads>();
    let settings = view.world();
    let taker = ctx.player(player).ok_or(PacketError::NotNow)?;
    let at = taker.location().ok_or(PacketError::NotNow)?;
    if in_cooldown(taker, ctx.now(), settings.portal_cooldown_ms()) {
        let too_early = Speech {
            speaker: EntityRef::player(taker.character()).into(),
            color: ChatColor::YELLOW,
            message: ChatText::new(TOO_EARLY),
        };
        ctx.send(player, &too_early);
        return Err(PacketError::NotNow);
    }
    if !is_alive(taker) {
        return Err(PacketError::NotNow);
    }
    let portal = first_within_reach(view.portals_on(at.map), at.cell, settings.portal_reach())
        .filter(|portal| may_take(portal.kind()) && !portal.is_disabled())
        .ok_or(PacketError::NotNow)?;
    match portal.destination() {
        Destination::Cell { map, cell } => teleport::put(ctx, player, map, cell).map_err(|_| PacketError::NotNow),
        // A random open cell of the map, chosen by the engine when it changes the map (also when the map is the
        // player's own: the reference server joins the map again).
        Destination::Random { map } => {
            ctx.request(Request::ChangeMap {
                player,
                map,
                cell: None,
            });
            Ok(())
        }
    }
}

/// Whether the player changed maps less than `cooldown_ms` ago: refused at `cooldown_ms − 1` after the change,
/// allowed at `cooldown_ms`. The change is the last time the player joined a map (entering the world, a portal, a
/// teleport to another map), not a move on its own map.
///
/// Source: reference server, portal request handler (refused while the last map change plus the cooldown is after
/// now; 2 s, 5 s on its Act 4 channels).
#[must_use]
pub fn in_cooldown(player: &Player, now: GameTime, cooldown_ms: u32) -> bool {
    now.millis_since(player.map_changed_at()) < u64::from(cooldown_ms)
}

/// Whether the player is alive: its hit points are above 0.
///
/// Source: reference server, a battle entity is alive while its hit points are above 0.
#[must_use]
pub const fn is_alive(player: &Player) -> bool {
    player.hp > 0
}

/// The first portal, in the order given (the content's: by ID), within `reach` cells of `cell` on each axis. Only the
/// first counts: a portal of a type nobody takes hides one behind it.
///
/// Source: reference server, portal request handler (the first portal of the map's list in the square around the
/// player, which the portal trigger then accepts or refuses).
#[must_use]
pub fn first_within_reach<'c>(
    portals: impl IntoIterator<Item = &'c PortalDef>,
    cell: CellPos,
    reach: u8,
) -> Option<&'c PortalDef> {
    portals
        .into_iter()
        .find(|portal| within_reach(cell, portal.cell(), u16::from(reach)))
}

/// Whether a player takes a portal of this type from a base map: the ordinary portal (`-1`), the time-space portal
/// (`0`), open (`2`), miniland (`3`), exit (`6`), effect (`9`), time-space (`12`) and shop teleport (`20`). Every other
/// type (closed ones, raids, the other effect codes) is refused here; the systems that open them (raids, time-spaces,
/// Act 4) take them their own way.
///
/// Source: reference server, portal trigger event (the types it lets through on a map that is not an instance).
#[must_use]
pub const fn may_take(kind: PortalType) -> bool {
    matches!(kind.code(), -1 | 0 | 2 | 3 | 6 | 9 | 12 | 20)
}
