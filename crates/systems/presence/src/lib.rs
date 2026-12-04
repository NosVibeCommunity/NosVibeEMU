//! Presence: entering and leaving maps (task 2.6, `docs/spec/world/entry.md` and `visibility.md`).
//!
//! - [`placement`]: where a character entering the world stands: a new character around the start point, a saved
//!   one where it was saved, or on a random walkable cell of its map when that cell is blocked or outside the grid.
//! - [`character`]: the map join slots that draw the joiner's own character and its map (`c_info`, `c_mode`,
//!   `equip`, `lev`, `stat`, `at`, `cond`, `eq`, `c_map`, `sc`).
//! - [`visibility`]: who sees whom. The joiner gets an `in` for every player present, every player present gets the
//!   joiner's; leaving, the leaver gets `c_map` and `mapout` and everyone left an `out`; a link a reload makes draws
//!   each side to the other. Invisible game masters are left out of all.
//! - [`commands`]: `player.invisible`, a game master hiding from the players of its map and showing again.
//!
//! The world entry slots (skills, inventory, gold, ...) stay empty: their systems come with later phases, and the
//! client draws the map and the character without them (`entry.md` §3).

pub mod character;
pub mod commands;
pub mod placement;
pub mod visibility;

use game_api::{EventKind, MapJoinSlot, Registrar};

/// The system's name in the registry.
pub const NAME: &str = "presence";

content::declare_reads!(
    /// What presence reads, every part at use: it keeps nothing derived from content (`docs/plan/phase-3.md`, the
    /// policy table). A name or music changed by a reload is seen at the player's next map join (owner, 2026-12-04).
    pub struct Reads {
        MapGrid: ReadAtUse,       // placements; the client map of `at`
        MapAttributes: ReadAtUse, // the name of `c_map`, the music of `at`, the links
        WorldSettings: ReadAtUse, // the start point and the safe place
    }
);

/// Registers presence: the content it reads, the placement, its map join slots and its event subscribers.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();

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
    r.on(EventKind::Linked, visibility::draw_across_a_new_link);

    commands::register(r);
}
