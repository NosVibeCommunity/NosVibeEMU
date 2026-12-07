//! Typed identifiers for everything the game refers to by number: items, monsters, maps, skills,
//! characters and so on. Live state stores these IDs, never copies of definitions.
//!
//! It also holds the game's small code tables that both the wire and the database use ([`Class`], [`Gender`],
//! [`HairStyle`], [`HairColor`], and the item codes [`Pocket`], [`EquipSlot`], [`ItemKind`], [`Rarity`]), so `packets` and `persistence` share one definition of each
//! (`docs/decisions/0004-lobby-crate.md`).
//!
//! This crate is the root of the graph and has no dependencies.

mod account;
mod appearance;
mod card;
mod channel;
mod character;
mod character_slot;
mod class;
mod family;
mod inventory;
mod item;
mod map;
mod monster;
mod portal;
mod server;
mod skill;
mod spawn;
mod text;
mod upgrade;

pub use account::AccountId;
pub use appearance::{Gender, HairColor, HairStyle, UnknownCode};
pub use card::CardId;
pub use channel::ChannelId;
pub use character::CharacterId;
pub use character_slot::CharacterSlot;
pub use class::Class;
pub use family::FamilyId;
pub use inventory::{EquipSlot, ItemKind, PartnerPart, Pocket, Rarity};
pub use item::{ItemInstanceId, ItemVnum};
pub use map::MapId;
pub use monster::MonsterVnum;
pub use portal::{PortalId, PortalType};
pub use server::ServerId;
pub use skill::SkillVnum;
pub use spawn::{SpawnId, SpawnKind};
pub use text::{TextKey, TextTable};
pub use upgrade::{CellonOptionId, RuneId, ShellOptionId};
