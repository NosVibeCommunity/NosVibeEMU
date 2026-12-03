//! Typed identifiers for everything the game refers to by number: items, monsters, maps, skills,
//! characters and so on. Live state stores these IDs, never copies of definitions.
//!
//! This crate is the root of the graph and has no dependencies.

mod channel;
mod character_slot;
mod item;
mod monster;
mod server;

pub use channel::ChannelId;
pub use character_slot::CharacterSlot;
pub use item::ItemVnum;
pub use monster::MonsterVnum;
pub use server::ServerId;
