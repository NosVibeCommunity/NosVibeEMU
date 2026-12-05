//! The live world of one shard: map instances and their lifecycle, the players table, timers, [`GameTime`], the
//! seeded generator, per-session output buffers and audiences, the players' items ([`items`]) and the shard's item
//! numbers, and estimators of what they cost in memory (`docs/spec/world/runtime.md`).
//!
//! Data and operations, no dispatch: the `shard` crate decides what happens when, systems (through `game-api`) what it
//! means. Deterministic (`AGENTS.md` §1.6): time and randomness come from outside ([`GameTime`], [`Rng`]), every
//! collection has a fixed order, and nothing here reads a clock, a file or the network.
//!
//! Later phases add the spatial index (Phase 4, behind the one position-change function of [`World`]), the other
//! entity tables, pathfinding scratch space and the reconcile framework.

mod cells;
mod instance;
pub mod items;
mod output;
mod player;
mod rng;
mod slab;
mod time;
mod timers;
mod world;

pub use cells::{
    LANDING_RADIUS, first_open_cell, landing_cell, nearest_walkable_cell, random_open_cell, random_walkable_cell,
};
pub use instance::{INLINE_PLAYERS, Lifecycle, MapInstance, MapInstanceId};
pub use output::{Audience, Flushed, OUTPUT_KEEP, OUTPUT_LIMIT};
pub use player::{
    Appearance, CharacterStats, Levels, Location, NewPlayer, Player, PlayerFlags, PlayerKey, Role, START_DIRECTION,
    SaveState, SessionId, Walk,
};
pub use rng::Rng;
pub use slab::{Slab, SlabKey, SlabLayoutError};
pub use time::GameTime;
pub use timers::{TimerKey, Timers};
pub use world::{Joined, Left, World, WorldError};
