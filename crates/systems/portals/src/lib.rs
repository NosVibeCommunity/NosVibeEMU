//! Portals: moving between maps and channels (task 2.8, `docs/spec/world/portals.md` and `channels.md`).
//!
//! - [`listing`]: the map join slot of the portals: one `gp` per portal of the map the player joins.
//! - [`take`]: `preq`: the player takes the first portal within reach, not within the cooldown after its last map
//!   change and only alive; a portal leads to a fixed cell or a random open cell of its destination map, through the
//!   engine's map change (out on the old map, the map join on the new one, a save), or, on the same map, to a fixed
//!   cell at once (`tp`).
//! - [`commands`]: `channel.move` (sends a player to another channel: the engine saves, then the host hands out the
//!   cross-channel ticket and sends `mz` and `it`). `player.teleport` is the world's command, in `runtime`.
//!
//! The reach arithmetic is `rules::position`, which movement shares. **No allocation per `preq` once warm:** the line
//! decodes into a `Copy` value, the portals of a map are a slice of the content version, and every answer goes through
//! `Ctx::send`, `Ctx::broadcast` or `Ctx::request`, which keep their capacity between steps.

pub mod commands;
pub mod listing;
pub mod take;
pub mod teleport;

use content::reload::{ContentPart, ReloadPolicy};
use game_api::{MapJoinSlot, Registrar};

/// The system's name in the registry.
pub const NAME: &str = "portals";

/// Registers portals: the content it reads, the `preq` handler, the portals' map join slot and `channel.move`.
pub fn register(r: &mut Registrar<'_>) {
    // Which portals stand on a map and where they lead, read at every `preq` and map join; the clients keep the `gp`
    // list each map join sent, which the portals reconciler repairs (task 3.3).
    r.reads(ContentPart::Portals, ReloadPolicy::Reconcile);
    // Destinations: walkable cells and random open cells of the target map.
    r.reads(ContentPart::MapGrid, ReloadPolicy::ReadAtUse);
    // The portal reach and cooldown.
    r.reads(ContentPart::WorldSettings, ReloadPolicy::ReadAtUse);

    r.packet("preq", take::take_portal);
    r.map_join(MapJoinSlot::Portals, listing::send_portals);

    r.command(commands::MOVE_CHANNEL);
}
