//! Moving on a map: walking, being moved, sitting, turning, and asking to take a portal.
//!
//! Sources: reference server, walk, sit, direction and portal request packets and handlers, and the entity packet
//! generators (`mv`, `tp`, `cond`, `rest`, `dir`); the client's walk sender for the check value.

use proto::{DecodeError, DecodeErrorKind, Field, Reader, Writer};
use proto_derive::Packet;

use crate::entity::EntityRef;

/// `walk`, client to server: the player walks to a cell.
///
/// Sent when the player clicks a cell, and again while walking (every step the client takes counts from its own
/// position); the server checks it and answers a refusal with `cond` and `tp`
/// (`docs/spec/world/packets.md` §2).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "walk")]
pub struct Walk {
    /// The target cell's column.
    pub x: u16,
    /// The target cell's row.
    pub y: u16,
    /// A check value of the target cell, [`Walk::check_of`]. The reference server ignores it.
    pub check: u8,
    /// The speed the client walks at.
    pub speed: u8,
}

impl Walk {
    /// The check value the client sends for a target cell: `1` when `(x + y) mod 3` is `1`, else `0` (game: the
    /// client's walk sender computes it from the two coordinates before sending).
    #[must_use]
    pub const fn check_of(x: u16, y: u16) -> u8 {
        ((x as u32 + y as u32) % 3 == 1) as u8
    }

    /// Whether [`Walk::check`] is the value the client computes for the target cell.
    #[must_use]
    pub const fn has_valid_check(&self) -> bool {
        self.check == Self::check_of(self.x, self.y)
    }
}

/// `mv`, server to client: an entity walks to a cell, at a speed. The map's other players draw it walking there.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "mv")]
pub struct Moved {
    /// Who walks.
    pub entity: EntityRef,
    /// The target cell's column.
    pub x: u16,
    /// The target cell's row.
    pub y: u16,
    /// The speed it walks at.
    pub speed: u8,
}

/// `cond`, server to client: what an entity may do, and its speed. The server sends the player's own after every
/// walk, and to correct the speed a walk announced.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "cond")]
pub struct Condition {
    /// The entity.
    pub entity: EntityRef,
    /// Whether it cannot attack.
    pub cannot_attack: bool,
    /// Whether it cannot move.
    pub cannot_move: bool,
    /// Its speed.
    pub speed: u8,
}

/// `tp`, server to client: an entity stands on a cell at once, without walking there. The server sends it to put a
/// player back where it is after a refused walk.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "tp")]
pub struct Teleported {
    /// The entity.
    pub entity: EntityRef,
    /// The cell's column.
    pub x: u16,
    /// The cell's row.
    pub y: u16,
    /// Always `0`; meaning unknown (the client reads it only when present).
    pub unknown_4: u8,
}

/// `rest`, client to server: sit down or stand up, for the player and the team mates listed.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "rest")]
pub struct Rest {
    /// How many entities the client says follow; the reference server ignores it and reads pairs to the end of the
    /// line.
    pub count: u8,
    /// The entities that sit down or stand up.
    #[packet(rest)]
    pub entities: RestEntities,
}

/// The entities of a [`Rest`]: pairs `<kind> <id>` to the end of the line, at most [`RestEntities::CAPACITY`].
///
/// A fixed array, so decoding a client's `rest` allocates nothing.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RestEntities {
    entities: [Option<EntityRef>; RestEntities::CAPACITY],
}

impl RestEntities {
    /// The most entities one `rest` carries: the player and its two team mates (a pet and a partner), the most the
    /// reference server's sit handler acts on.
    pub const CAPACITY: usize = 3;

    /// The entities in `list`, or `None` when there are more than [`RestEntities::CAPACITY`].
    #[must_use]
    pub fn new(list: &[EntityRef]) -> Option<Self> {
        if list.len() > Self::CAPACITY {
            return None;
        }
        let mut entities = [None; Self::CAPACITY];
        for (slot, entity) in entities.iter_mut().zip(list) {
            *slot = Some(*entity);
        }
        Some(Self { entities })
    }

    /// The entities, in line order.
    pub fn iter(&self) -> impl Iterator<Item = EntityRef> + '_ {
        self.entities.iter().map_while(|entity| *entity)
    }

    /// How many entities there are.
    #[must_use]
    pub fn len(&self) -> usize {
        self.iter().count()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.entities[0].is_none()
    }
}

/// Reads pairs to the end of the line; more than [`RestEntities::CAPACITY`] is [`DecodeErrorKind::TrailingElements`].
/// Written with a space between pairs; without any, nothing is written (the line then ends with a space after the
/// count, which the client never sends).
impl Field<'_> for RestEntities {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, entity) in self.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            entity.encode(w);
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let mut entities = [None; Self::CAPACITY];
        let mut slots = entities.iter_mut();
        while !r.is_at_end() {
            let slot = slots
                .next()
                .ok_or(DecodeError::new(DecodeErrorKind::TrailingElements))?;
            *slot = Some(EntityRef::decode(r)?);
        }
        Ok(Self { entities })
    }
}

/// `rest`, server to client: an entity sits down or stands up.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "rest")]
pub struct RestState {
    /// The entity.
    pub entity: EntityRef,
    /// Whether it now sits.
    pub sitting: bool,
}

/// `dir`, client to server: turn an entity (the player, or one of its mates) to face a direction.
///
/// The direction comes first, unlike in the server's `dir` ([`Turned`]).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "dir")]
pub struct Turn {
    /// The direction to face, `0..=7` (meanings: `docs/spec/world/packets.md`, open question).
    pub direction: u8,
    /// The entity to turn.
    pub entity: EntityRef,
}

/// `dir`, server to client: an entity faces a direction.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "dir")]
pub struct Turned {
    /// The entity.
    pub entity: EntityRef,
    /// The direction it faces.
    pub direction: u8,
}

/// `preq`, client to server: take the portal the player stands on (or next to).
///
/// The client sends it bare; a dialog that asks to confirm a portal answers with `#preq^1` (a return line: the `#`
/// before the header marks a dialog's answer), whose `1` is [`TakePortal::confirmed`].
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "preq")]
pub struct TakePortal {
    /// Whether the player confirmed a dialog about the portal; absent from the bare request.
    pub confirmed: Option<bool>,
}
