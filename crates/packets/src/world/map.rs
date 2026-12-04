//! The map and who is on it: where the player stands (`at`), the map's name (`c_map`), its portals (`gp`), the
//! players who appear (`in`), the entities that leave (`out`) and the player's own departure (`mapout`).
//!
//! Sources: reference server, the `at`, `c_map`, `gp`, `in` (player layout), `out` and `mapout` packets and their
//! generators, the map join event (everyone present is sent to the joiner and the joiner to everyone present) and the
//! map leave event.

use ids::{CharacterId, Class, Gender, HairColor, HairStyle, ItemVnum, MapId, PortalId, PortalType};
use proto::{DecodeError, Field, Nullable, Reader, Writer};
use proto_derive::Packet;

use crate::entity::{EntityKind, EntityRef};
use crate::world::appearance::{UpgradeRarity, WornItems};
use crate::world::character::FamilyRef;

/// `at`, server to client: the player stands on this map, on this cell. The client loads the map.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "at")]
pub struct MapArrival {
    /// The player's character.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// The client map to draw (the map's own, or the one it is drawn as).
    #[packet(as = u16)]
    pub map: MapId,
    /// The cell's column.
    pub x: u16,
    /// The cell's row.
    pub y: u16,
    /// The direction the player faces; the reference server always sends `2`.
    pub direction: u8,
    /// `2` for a game master, `0` otherwise.
    pub gm_flag: u8,
    /// The music to play.
    pub music: u32,
    /// Always `-1`; meaning unknown.
    pub unknown_7: i32,
}

/// `c_map`, server to client: the name of the map the player is on (or leaves).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "c_map")]
pub struct ClientMap {
    /// Always `0`; meaning unknown (the client does not read it).
    pub unknown_0: u8,
    /// The text ID of the map's name.
    pub name_id: u32,
    /// Whether the player enters the map (`1`) rather than leaves it.
    pub entering: bool,
}

/// `gp`, server to client: a portal of the map, one packet per portal.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "gp")]
pub struct PortalOnMap {
    /// The portal's column.
    pub x: u16,
    /// The portal's row.
    pub y: u16,
    /// The map it leads to (the map, not the client map it is drawn as: reference server, `gp` generation).
    #[packet(as = u16)]
    pub destination: MapId,
    /// How the client draws it.
    #[packet(as = i8)]
    pub portal_type: PortalType,
    /// The portal's number; the client does not read it (client notes: its `gp` handler reads fields 0 to 3 and 5).
    #[packet(as = u32)]
    pub portal: PortalId,
    /// Whether it is drawn disabled.
    pub disabled: bool,
}

/// The first field of a player's `in`: `1`, the player kind ([`EntityKind::Player`]). Decoding another kind is
/// [`proto::DecodeErrorKind::InvalidValue`], so another layout of `in` (an NPC's, a monster's) never reads as a player.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct PlayerTag;

impl Field<'_> for PlayerTag {
    fn encode(&self, w: &mut Writer<'_>) {
        EntityKind::Player.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match EntityKind::decode(r)? {
            EntityKind::Player => Ok(Self),
            _ => Err(DecodeError::new(proto::DecodeErrorKind::InvalidValue)),
        }
    }
}

/// `in` of a player, server to client: a player is on the map. The joiner gets one per player present, and every
/// player present gets the joiner's.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "in")]
pub struct PlayerIn<'a> {
    /// `1`: the player layout of `in`.
    pub kind: PlayerTag,
    /// The character's name.
    pub name: &'a str,
    /// Always `-`; meaning unknown.
    pub unknown_2: &'a str,
    /// The character.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// Its column.
    pub x: u16,
    /// Its row.
    pub y: u16,
    /// The direction it faces.
    pub direction: u8,
    /// `2` for a game master, `0` otherwise.
    pub gm_flag: u8,
    /// Its gender.
    #[packet(as = u8)]
    pub gender: Gender,
    /// Its hair style.
    #[packet(as = u8)]
    pub hair_style: HairStyle,
    /// The hair colour drawn: its own, or the design of a dyeable hat it wears.
    #[packet(as = u8)]
    pub hair_color: HairColor,
    /// Its class.
    #[packet(as = u8)]
    pub class: Class,
    /// What it wears.
    pub worn: WornItems,
    /// Its HP in percent.
    pub hp_percent: u8,
    /// Its MP in percent.
    pub mp_percent: u8,
    /// Whether it sits.
    pub sitting: bool,
    /// Its group, `-1` without one.
    pub group: Nullable<u64>,
    /// `4` when it wears a fairy, `0` otherwise.
    pub fairy_flag: u8,
    /// The fairy's element.
    pub fairy_element: u8,
    /// Whether a fairy booster is in use.
    pub fairy_boosted: bool,
    /// The form the fairy is drawn as, `0` without a fairy.
    pub fairy_morph: u32,
    /// Whether the client skips the appearing effect ("0 when the in effect is shown"): the reference server's map
    /// join sends `0` in the `in`s a newcomer receives of the players present, and `1` in the newcomer's `in` the
    /// players present receive.
    pub no_entry_effect: bool,
    /// The form it is drawn as, `0` for its own.
    pub morph: u32,
    /// The main weapon's marks, `0` without one.
    pub main_weapon: UpgradeRarity,
    /// The armour's marks, `0` without one.
    pub armor: UpgradeRarity,
    /// Its family, `-1` without one.
    pub family: Nullable<FamilyRef>,
    /// Its family's name, `-` without one; `^` for every space.
    pub family_name: &'a str,
    /// The reputation icon, or minus the dignity icon when its dignity is low.
    pub reputation_icon: i16,
    /// Whether it is invisible.
    pub invisible: bool,
    /// The upgrade of its form.
    pub morph_upgrade: u8,
    /// Its faction on a faction map (`3` angel, `4` demon), `0` elsewhere.
    pub faction: u8,
    /// The second upgrade of its form.
    pub morph_upgrade_2: u8,
    /// Its level.
    pub level: u8,
    /// Its family's level, `0` without one.
    pub family_level: u8,
    /// Always `0|0|0`; meaning unknown.
    pub unknown_33: &'a str,
    /// The arena winner mark, `0` without one.
    pub arena_winner: u8,
    /// The compliments it received.
    pub compliment: i16,
    /// Its size: `100` unless something changed it.
    pub size: u8,
    /// Its hero level.
    pub hero_level: u8,
    /// The item of the title it shows, `0` without one.
    #[packet(as = u32)]
    pub title: ItemVnum,
}

/// `out`, server to client: an entity left the map (or is no longer seen); the client removes it.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "out")]
pub struct EntityOut {
    /// The entity.
    pub entity: EntityRef,
}

/// `cl`, server to client: whether the client draws a player as invisible.
///
/// Source: reference server, invisibility packet (`cl <character> <invisible> <gm invisible>`); it sends it with
/// `invisible` set for every player of a linked map after its `in` (map join), and with a game master's
/// invisibility. `docs/spec/world/visibility.md` §1.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "cl")]
pub struct Invisibility {
    /// The player.
    #[packet(as = u64)]
    pub character: CharacterId,
    /// Drawn as invisible.
    pub invisible: bool,
    /// Invisible as a game master.
    pub gm_invisible: bool,
}

/// `mapout`, server to client: the player left its map; the client clears the map and hides its interface until the
/// next `at`.
///
/// Source: reference server, map leave event (sent to the leaver after `c_map` with `entering` = 0); client notes,
/// the `mapout` handler (resets the map state and hides the world interface).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "mapout")]
pub struct MapLeft;

/// `mapclear`, server to client: the client removes what it draws on its map, then the server sends the map's
/// entities again (each portal's `gp`; later monsters, NPCs and drops). The player stays where it is: no map change.
///
/// Source: reference server, the map clear packet (no fields) and its map clear extension (broadcast to the map
/// instance, then every entity of the map again: portals, monsters, drops, NPCs; no player), sent when a portal is
/// removed from a live map; client notes, the `mapclear` handler. What the client removes (the players drawn on the
/// map too?) is an open question of `docs/spec/world/packets.md` §7.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "mapclear")]
pub struct MapClear;
