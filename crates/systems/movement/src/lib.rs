//! Movement: walking, sitting and turning on a map (task 2.7, `docs/spec/world/movement.md`).
//!
//! - [`walk`]: the walk check. A `walk` to a walkable cell within the speed-based tolerance of where the server
//!   expects the client, that the player's movement budget pays for (walks in a row cover no more than its speed
//!   allows in their time) and that a way round any wall reaches within 1.5 × the tolerance, moves the player (and
//!   marks it for saving), sends `mv` to the rest of the map and `cond` to the walker; any other `walk` leaves the
//!   player where it is and answers `cond` and `tp`.
//! - [`rest`]: `rest` sits the player down or stands it up, for the whole map to see; leaving a map stands it up.
//! - [`turn`]: `dir` turns the player, for the whole map to see.
//!
//! The arithmetic of the check (distances, tolerance, a walk's length in time, the expected cell, the budget) is
//! `rules::position`, which portals share; the way round walls is searched in the world's path scratch
//! (`world::path::PathFinder::walkable_within`).
//!
//! **No allocation per packet once warm.** Every packet of this system is decoded into a `Copy` value borrowed from
//! the line, the check is integer arithmetic on the stack, the player's row is changed in place, and every answer
//! goes through `Ctx::send` and `Ctx::broadcast`, which write into the shard's scratch text and output buffers: they
//! keep their capacity between steps, so once a session's buffer has grown to a step's output nothing here
//! allocates.

pub mod rest;
pub mod turn;
pub mod walk;

use game_api::{EventKind, Registrar};

/// The system's name in the registry.
pub const NAME: &str = "movement";

content::declare_reads!(
    /// What movement reads, at every walk: it keeps nothing derived from content (the engine keeps the cells and
    /// reconciles them).
    pub struct Reads {
        MapGrid: ReadAtUse,       // walkability of the target cell and of the way to it
        WorldSettings: ReadAtUse, // the walk tolerances
    }
);

/// Registers movement: the content it reads, its packet handlers and its event subscriber.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();

    r.packet("walk", walk::walk);
    r.packet("rest", rest::rest);
    r.packet("dir", turn::turn);

    r.on(EventKind::LeftMap, rest::stand_up_on_leaving);
}
