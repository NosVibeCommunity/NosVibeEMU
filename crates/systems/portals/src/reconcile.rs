//! The portals' reconciler: what the clients on a map are sent after a reload changed its portals
//! (`docs/spec/world/portals.md` §4, `docs/spec/content/reload.md` §5).

use crate::Reads;
use crate::listing::portal_on_map;
use content::Diff;
use game_api::{Audience, Ctx, MapInstance, MapInstanceId, Request};

/// After a commit that changed the portals standing on an instance's map, before or after: when a portal that stood
/// there is gone (removed, or moved to another map or cell), the instance gets `mapclear` and every entity of the map
/// again (`Request::RefreshEntities`: each portal's `gp`, later monsters, NPCs and drops; no player is drawn again);
/// otherwise each portal added there or changed (destination, type, disabled mark) gets its `gp`, to the instance
/// (each map shows its own portals: not to a linked map). An instance without players has nothing drawn: nothing is
/// sent.
///
/// Source: reference server, portal changes on a live map (a new or changed portal is one `gp` broadcast to the map:
/// its portal spawn, and its portal lock sending `gp` again with the new type or disabled mark; a removed portal is
/// its map clear: `mapclear`, then every entity of the map again).
pub fn reconcile_portals(ctx: &mut Ctx<'_>, diff: &Diff, instance: MapInstanceId) {
    let Some(open) = ctx.world().instance(instance) else {
        return;
    };
    if open.players().is_empty() {
        return;
    }
    let map = MapInstance::map(open);
    let now = ctx.view::<Reads>();
    let Some(before) = ctx.previous_view::<Reads>() else {
        return;
    };
    let gone = before.portals_on(map).any(|old| {
        now.portal(old.id())
            .is_none_or(|new| new.map() != map || new.cell() != old.cell())
    });
    if gone {
        ctx.request(Request::RefreshEntities { instance });
        return;
    }
    let portals = diff.portals();
    for portal in now.portals_on(map) {
        let id = portal.id();
        if portals.added().binary_search(&id).is_ok() || portals.changed().binary_search(&id).is_ok() {
            ctx.broadcast(Audience::Instance(instance), &portal_on_map(portal));
        }
    }
}
