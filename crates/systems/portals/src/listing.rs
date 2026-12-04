//! The portals of a map, as the joiner sees them (`docs/spec/world/portals.md` §1).

use content::PortalDef;
use game_api::{Ctx, Player, PlayerKey};
use packets::world::PortalOnMap;

/// The map join slot of the portals: one `gp` per portal standing on the joiner's map, in the order of their IDs.
///
/// Source: reference server, map instance (the entity packets of a map start with one `gp` per portal of the
/// instance, in the order loaded) and `gp` generation. The destination is the map the portal leads to, not the client
/// map it is drawn as.
pub fn send_portals(ctx: &mut Ctx<'_>, joiner: PlayerKey) {
    let Some(map) = ctx.player(joiner).and_then(Player::location).map(|at| at.map) else {
        return;
    };
    // The portals borrow from the content version, not from the context: the loop holds no borrow of `ctx`.
    let view = ctx.view::<crate::Reads>();
    for portal in view.portals_on(map) {
        ctx.send(joiner, &portal_on_map(portal));
    }
}

/// A portal's `gp`.
#[must_use]
pub const fn portal_on_map(portal: &PortalDef) -> PortalOnMap {
    let cell = portal.cell();
    PortalOnMap {
        x: cell.x,
        y: cell.y,
        destination: portal.destination().map(),
        portal_type: portal.kind(),
        portal: portal.id(),
        disabled: portal.is_disabled(),
    }
}
