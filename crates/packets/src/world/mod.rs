//! Being in the world: what the server sends when a player enters a map so the client draws the map and the
//! character (the map-join packets), and the players who come and go.
//!
//! Sources: reference server, the initial map join and the map join event (what is sent, in which order), the map
//! join and leave broadcasts, and the generators of each packet. The order the server sends them in is the entry
//! sequence of `docs/spec/world/packets.md` §1.
//!
//! - [`character`]: the player's own character (`c_info`, `c_mode`, `lev`, `stat`, `sc`).
//! - [`appearance`]: what a character wears (`eq`, `equip`, `pairy`) and the pieces shared with `in`.
//! - [`map`]: the map and who is on it (`at`, `c_map`, `gp`, `in`, `out`, `mapout`,
//!   `mapclear`).

pub mod appearance;
pub mod character;
pub mod map;

pub use appearance::{
    Appearance, EquipmentList, EquippedItem, EquippedItems, FairyLook, PaddedUpgradeRarity, UpgradeRarity, WornItems,
};
pub use character::{
    CameraZoom, CharacterInfo, CharacterMode, CharacterScale, FamilyRef, GenderChanged, Levels, OptionToggle,
    Statistics, Vitals,
};
pub use map::{ClientMap, EntityOut, Invisibility, MapArrival, MapClear, MapLeft, PlayerIn, PlayerTag, PortalOnMap};
