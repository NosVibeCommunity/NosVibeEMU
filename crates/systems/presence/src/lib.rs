//! Presence: entering and leaving maps (task 2.6, `docs/spec/world/entry.md` and `visibility.md`).
//!
//! - [`placement`]: where a character entering the world stands: a new character around the start point, a saved
//!   one where it was saved, or on a random walkable cell of its map when that cell is blocked or outside the grid.
//! - [`character`]: the map join slots that draw the joiner's own character and its map (`c_info`, `c_mode`,
//!   `at`, `c_map`); `stat`, `cond` and `sc` are the stats system's (the character window, from the stat sheet).
//! - [`look`]: how a character looks from what it wears: `eq` and `pairy` at the map join, again to the map when the
//!   inventory system says a worn item changed (`Equipped`, `TakenOff`), and the worn items and fairy of `in`; the
//!   form a transformed character is drawn as (`c_mode`, the form fields of `c_info` and `in`), to the map when the
//!   specialists system says it changed (`Transformed`, `TurnedBack`).
//! - [`visibility`]: who sees whom. The joiner gets an `in` for every player present, every player present gets the
//!   joiner's; leaving, the leaver gets `c_map` and `mapout` and everyone left an `out`; a link a reload makes draws
//!   each side to the other. Invisible game masters are left out of all.
//! - [`commands`]: `player.invisible`, a game master hiding from the players of its map and showing again.
//! - [`class`]: `player.class`, a game master changing a character's class and drawing its new look.
//! - [`gm_look`]: a game master's commands on a character's look: gender, hair colour and style, size, camera zoom,
//!   an effect played on it.
//! - [`options`]: `gop`, the character's options (D158): stored with the client's polarity, synced to the realm,
//!   confirmed, drawn again by `stat`; the hidden hat in `eq` and `in` ([`look`]).
//! - [`emote`]: `guri`, owned here: each kind goes to the handler registered for it ([`game_api::Registrar::guri`]);
//!   presence's own is the emote (kind 10), its effect to the map.
//!
//! The equipment window (`equip`) and the world entry's inventory are the inventory system's; the other world entry
//! slots (skills, gold, ...) stay empty: their systems come with later phases (`entry.md` §3).

pub mod character;
pub mod class;
pub mod commands;
pub mod emote;
pub mod gm_look;
pub mod look;
pub mod options;
pub mod placement;
pub mod visibility;

use game_api::{EventKind, MapJoinSlot, Registrar};

/// The system's name in the registry.
pub const NAME: &str = "presence";

content::declare_reads!(
    /// What presence reads, every part at use: it keeps nothing derived from content (`docs/plan/phase-3.md`, the
    /// policy table). A name or music changed by a reload is seen at the player's next map join (owner, 2026-12-04).
    pub struct Reads {
        MapGrid: ReadAtUse,        // placements; the client map of `at`
        MapAttributes: ReadAtUse,  // the name of `c_map`, the music of `at`, the links
        WorldSettings: ReadAtUse,  // the start point and the safe place
        ItemStats: ReadAtUse,      // a worn fairy's element and rate (`pairy`, `in`)
        ItemAttributes: ReadAtUse, // a worn fairy's look
    }
);

/// Registers presence: the content it reads, the placement, its map join slots and its event subscribers.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();

    r.placement(placement::place);

    r.map_join(MapJoinSlot::CharacterInfo, character::send_info);
    r.map_join(MapJoinSlot::CharacterMode, character::send_mode);
    r.map_join(MapJoinSlot::At, character::send_arrival);
    r.map_join(MapJoinSlot::EquipmentLook, look::send_look);
    r.map_join(MapJoinSlot::MapName, character::send_map_name);
    r.map_join(MapJoinSlot::Fairy, look::send_fairy);
    r.map_join(MapJoinSlot::Players, visibility::send_players_present);

    r.on(EventKind::JoinedMap, visibility::announce_arrival);
    r.on(EventKind::JoinedMap, gm_look::on_joined);
    r.on(EventKind::LeftMap, visibility::announce_departure);
    r.on(EventKind::Linked, visibility::draw_across_a_new_link);
    r.on(EventKind::Equipped, look::show_change);
    r.on(EventKind::TakenOff, look::show_change);
    r.on(EventKind::Transformed, look::show_form);
    r.on(EventKind::TurnedBack, look::show_form);
    r.on(EventKind::ItemChanged, look::show_card_change);

    // `guri` is presence's; each kind is a registration (D134): presence's own emotes, the upgrades system's 204
    // and 205.
    r.packet("guri", emote::dispatch);
    r.packet("gop", options::toggle);
    r.guri(packets::chat::Guri::EMOTE, emote::request);

    commands::register(r);
    class::register(r);
    gm_look::register(r);
}
