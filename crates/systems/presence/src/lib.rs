//! Presence: entering and leaving maps (task 2.6, `docs/spec/world/entry.md` and `visibility.md`).
//!
//! - [`placement`]: where a character entering the world stands: a new character around the start point, a saved
//!   one where it was saved, or on a random walkable cell of its map when that cell is blocked or outside the grid.
//! - [`character`]: the map join slots that draw the joiner's own character and its map (`c_info`, `c_mode`,
//!   `equip`, `lev`, `stat`, `at`, `cond`, `eq`, `c_map`, `sc`).
//! - [`visibility`]: who sees whom. The joiner gets an `in` for every player present, every player present gets the
//!   joiner's; leaving, the leaver gets `c_map` and `mapout` and everyone left an `out`. Invisible game masters are
//!   left out of both.
//! - [`commands`]: `player.invisible`, a game master hiding from the players of its map and showing again.
//!
//! The world entry slots (skills, inventory, gold, ...) stay empty: their systems come with later phases, and the
//! client draws the map and the character without them (`entry.md` §3).

pub mod character;
pub mod commands;
pub mod placement;
pub mod visibility;

use content::reload::{ContentPart, ReloadPolicy};
use game_api::{EventKind, MapJoinSlot, Registrar};

/// The system's name in the registry.
pub const NAME: &str = "presence";

/// Registers presence: the content it reads, the placement, its map join slots and its event subscribers.
pub fn register(r: &mut Registrar<'_>) {
    // Every read is at use: presence keeps nothing derived from content (`docs/plan/phase-3.md`, the policy table).
    r.reads(ContentPart::MapGrid, ReloadPolicy::ReadAtUse);
    r.reads(ContentPart::MapAttributes, ReloadPolicy::ReadAtUse);
    r.reads(ContentPart::WorldSettings, ReloadPolicy::ReadAtUse);

    r.placement(placement::place);

    r.map_join(MapJoinSlot::CharacterInfo, character::send_info);
    r.map_join(MapJoinSlot::CharacterMode, character::send_mode);
    r.map_join(MapJoinSlot::Equipment, character::send_equipment);
    r.map_join(MapJoinSlot::Level, character::send_levels);
    r.map_join(MapJoinSlot::Stats, character::send_vitals);
    r.map_join(MapJoinSlot::At, character::send_arrival);
    r.map_join(MapJoinSlot::Condition, character::send_condition);
    r.map_join(MapJoinSlot::EquipmentLook, character::send_look);
    r.map_join(MapJoinSlot::MapName, character::send_map_name);
    r.map_join(MapJoinSlot::StatSheet, character::send_statistics);
    r.map_join(MapJoinSlot::Players, visibility::send_players_present);

    r.on(EventKind::JoinedMap, visibility::announce_arrival);
    r.on(EventKind::LeftMap, visibility::announce_departure);

    commands::register(r);
}
