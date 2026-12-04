//! Portals: moving between maps and channels (task 2.8, `docs/spec/world/portals.md` and `channels.md`).
//!
//! - [`listing`]: the map join slot of the portals: one `gp` per portal of the map the player joins.
//! - [`take`]: `preq`: the player takes the first portal within reach, not within the cooldown after its last map
//!   change and only alive; a portal leads to a fixed cell or a random open cell of its destination map, through the
//!   engine's map change (out on the old map, the map join on the new one, a save), or, on the same map, to a fixed
//!   cell at once (`tp`).
//! - [`commands`]: `channel.move` (sends a player to another channel: the engine saves, then the host hands out the
//!   cross-channel ticket and sends `mz` and `it`). `player.teleport` is the world's command, in `runtime`.
//! - [`reconcile`]: after a reload that changed the portals of a map, its players' clients get what changed: `gp` for
//!   each portal added or changed, or `mapclear` and the map's entities again when one is gone or moved.
//!
//! The reach arithmetic is `rules::position`, which movement shares. **No allocation per `preq` once warm:** the line
//! decodes into a `Copy` value, the portals of a map are a slice of the content version, and every answer goes through
//! `Ctx::send`, `Ctx::broadcast` or `Ctx::request`, which keep their capacity between steps.

pub mod commands;
pub mod listing;
pub mod reconcile;
pub mod take;
pub mod teleport;

use content::reload::ContentPart;
use game_api::{MapJoinSlot, Registrar};

/// The system's name in the registry.
pub const NAME: &str = "portals";

content::declare_reads!(
    /// What portals reads. Which portals stand on a map and where they lead is read at every `preq` and map join; the
    /// clients keep the `gp` list each map join sent, which [`reconcile`] repairs after a reload. Not the grid: the
    /// engine checks a destination cell and picks a random one when it moves the player (the probe found that this
    /// system never read it, `docs/spec/content/reload.md` §7).
    pub struct Reads {
        Portals: Reconcile,       // the portals of a map; the clients' `gp` lists
        WorldSettings: ReadAtUse, // the portal reach and cooldown
    }
);

/// Registers portals: the content it reads and its reconciler, the `preq` handler, the portals' map join slot and
/// `channel.move`.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();
    // The state it keeps is the clients' (the `gp`s drawn): no server-side checker; the probe checks it through its
    // client model.
    r.reconcile(ContentPart::Portals, reconcile::reconcile_portals, None);

    r.packet("preq", take::take_portal);
    r.map_join(MapJoinSlot::Portals, listing::send_portals);

    r.command(commands::MOVE_CHANNEL);
}
