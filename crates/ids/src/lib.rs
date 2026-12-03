//! Typed identifiers for everything the game refers to by number: items, monsters, maps, skills,
//! characters and so on. Live state stores these IDs, never copies of definitions.
//!
//! This crate is the root of the graph and has no dependencies.

mod account;
mod character;
mod map;

pub use account::AccountId;
pub use character::CharacterId;
pub use map::MapId;
