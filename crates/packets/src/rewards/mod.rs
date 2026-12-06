//! Experience, levels, drops and pickup (`docs/spec/rewards/experience.md`, `drops.md`): `levelup`, `gold`, items on
//! the ground (`drop` when one falls, `in 9` at a map join; `out 9` is [`crate::world::EntityOut`]), `get` both ways and
//! `icon`. `lev` is [`crate::world::Levels`], `eff` [`crate::monsters::EntityEffect`].
//!
//! Sources: reference server, the `levelup`, `gold`, `drop`, `in` of a dropped item, `get` (client and server) and
//! `icon` packets and their generators.

use crate::entity::{EntityKind, EntityRef};
use proto::{DecodeError, DecodeErrorKind, Field, Reader, Writer};
use proto_derive::Packet;

/// `levelup`, server to the player: its level (or job or hero level) rose; the client plays its sound.
///
/// Source: reference server, the level-up packet (`levelup <character>`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "levelup")]
pub struct LevelUp {
    /// The character.
    pub character: u64,
}

/// `gold`, server to the player: the gold it carries and the gold in its bank (in hundreds).
///
/// Source: reference server, the gold packet and its generator (`gold <gold> <bank gold / 100>`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "gold")]
pub struct Gold {
    /// The gold carried.
    pub gold: u64,
    /// The bank's gold in hundreds (`0`: no bank yet).
    pub bank: u64,
}

/// The first field of a ground item's `in`: `9` ([`EntityKind::Object`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct ObjectTag;

impl Field<'_> for ObjectTag {
    fn encode(&self, w: &mut Writer<'_>) {
        EntityKind::Object.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match EntityKind::decode(r)? {
            EntityKind::Object => Ok(Self),
            _ => Err(DecodeError::new(DecodeErrorKind::InvalidValue)),
        }
    }
}

/// `in 9`, server to client: an item lies on the map; a map join lists each.
///
/// Source: reference server, the dropped item's `in` packet (`in 9 <vnum> <id> <x> <y> <amount> <quest> 0 -1`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "in")]
pub struct GroundIn {
    /// `9`: the object layout of `in`.
    pub kind: ObjectTag,
    /// The item.
    pub vnum: u32,
    /// Its client ID on the instance.
    pub id: u32,
    /// Its column.
    pub x: u16,
    /// Its row.
    pub y: u16,
    /// How many (gold: the amount).
    pub amount: u32,
    /// Whether it is a quest item.
    pub quest: bool,
    /// Always `0`.
    pub unknown_7: i32,
    /// Always `-1`.
    pub unknown_8: i32,
}

impl GroundIn {
    /// A ground item's `in 9`, not a quest item.
    #[must_use]
    pub const fn new(vnum: u32, id: u32, x: u16, y: u16, amount: u32) -> Self {
        Self {
            kind: ObjectTag,
            vnum,
            id,
            x,
            y,
            amount,
            quest: false,
            unknown_7: 0,
            unknown_8: -1,
        }
    }
}

/// `drop`, server to the instance: an item fell on the map (a kill's drop).
///
/// Source: reference server, the drop packet and its generator (`drop <vnum> <id> <x> <y> <amount> <quest> <owner>`,
/// the owner `-1` for none).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "drop")]
pub struct GroundDrop {
    /// The item.
    pub vnum: u32,
    /// Its client ID on the instance.
    pub id: u32,
    /// Its column.
    pub x: u16,
    /// Its row.
    pub y: u16,
    /// How many (gold: the amount).
    pub amount: u32,
    /// Whether it is a quest item.
    pub quest: bool,
    /// The character who may pick it up first, `-1` for anyone.
    pub owner: i64,
}

/// `get`, client to server: a player (or its pet) picks up an item from the ground.
///
/// Source: reference server, the client's get packet (`get <picker type> <picker id> <item id>`) and its handler.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "get")]
pub struct PickUp {
    /// Who picks it up (`1 <character>`, or a pet as `2 <id>`).
    pub picker: EntityRef,
    /// The item's client ID.
    pub id: u32,
}

/// `get`, server to the instance: an item was picked up; the client takes it off the ground.
///
/// Source: reference server, the server's get packet (`get <picker type> <picker id> <item id> 0`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "get")]
pub struct PickedUp {
    /// Who picked it up.
    pub picker: EntityRef,
    /// The item's client ID.
    pub id: u32,
    /// Always `0`.
    pub unknown_3: i32,
}

/// `icon`, server to the player: the icon of what it just got over its head.
///
/// Source: reference server, the icon packet and its generator (`icon <type> <id> <1 item, 2 skill> <vnum>`), sent
/// after a pickup.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "icon")]
pub struct Icon {
    /// Over whom.
    pub entity: EntityRef,
    /// `1`: an item; `2`: a skill.
    pub kind: u8,
    /// The item or skill.
    pub vnum: u32,
}

impl Icon {
    /// The icon of an item.
    pub const ITEM: u8 = 1;
}
