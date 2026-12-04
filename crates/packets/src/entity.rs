//! Which entity of a map a packet is about: the pair `<kind> <id>` that leads `mv`, `out`, `cond`, `tp`, `rest`,
//! `dir`, `say` and the others that apply to any entity.
//!
//! Source: reference server, visual type enum and the entity packet generators (they write the entity's type, then
//! its ID).

use ids::CharacterId;
use proto::{DecodeError, Field, Reader, Writer};
use proto_derive::Packet;

/// The kind of an entity, as the client numbers it.
///
/// Source: reference server, visual type enum.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum EntityKind {
    /// `1`: a player character.
    Player = 1,
    /// `2`: a non-player character; mates and partners are sent as this kind too.
    Npc = 2,
    /// `3`: a monster.
    Monster = 3,
    /// `9`: an object on the ground (a dropped item).
    Object = 9,
}

/// An entity of a map: its kind, then its ID, as two fields.
///
/// What the ID numbers depends on the kind: a player's is its [`CharacterId`]; the other kinds number their own
/// entities (monsters and NPCs per map, from Phase 4), and get their typed accessors with the phases that bring them.
/// Phase 2 only builds player references ([`EntityRef::player`]); decoding accepts every kind, so a client line about
/// a mate still decodes and the system that reads it decides.
///
/// Written as two fields of a line (`1 42`): it belongs at the top level of a packet, never inside a sub-packet.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EntityRef {
    kind: EntityKind,
    id: u64,
}

impl EntityRef {
    /// A player character.
    #[must_use]
    pub const fn player(character: CharacterId) -> Self {
        Self {
            kind: EntityKind::Player,
            id: character.get(),
        }
    }

    /// The entity's kind.
    #[must_use]
    pub const fn kind(self) -> EntityKind {
        self.kind
    }

    /// The character, when the entity is a player.
    #[must_use]
    pub const fn as_player(self) -> Option<CharacterId> {
        match self.kind {
            EntityKind::Player => Some(CharacterId::new(self.id)),
            _ => None,
        }
    }

    /// The ID as sent, whatever the kind: for logs and for the kinds that have no typed ID yet.
    #[must_use]
    pub const fn raw_id(self) -> u64 {
        self.id
    }
}

impl Field<'_> for EntityRef {
    fn encode(&self, w: &mut Writer<'_>) {
        self.kind.encode(w);
        w.separator(b' ');
        self.id.encode(w);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let kind = EntityKind::decode(r)?;
        let id = u64::decode(r)?;
        Ok(Self { kind, id })
    }
}
