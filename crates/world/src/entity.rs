//! What stands on a map instance besides its players: the keys of monsters, NPCs, ground items and mates, the [`Entity`]
//! that names any of them, and the [`ClientId`] the client knows each by (`docs/spec/monsters/entities.md` §1).

use crate::instance::MapInstanceId;
use crate::player::PlayerKey;
use crate::slab::SlabKey;
use core::fmt;

/// The number the client knows a monster, an NPC or a ground item by: one counter per map instance, from 1, never
/// given twice while the instance lives (a monster that respawns gets a new one). Players keep their character IDs;
/// the entity's visual type (`in 2`, `in 3`, `in 9`) tells the kinds apart.
///
/// Source: plan (`docs/plan/phase-5.md`, D81: from 1); the reference server numbers its map entities from one counter
/// per map instance too, from 25001 (`docs/spec/monsters/entities.md`, open question 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ClientId(u32);

impl ClientId {
    /// The ID with this number.
    #[must_use]
    pub const fn new(number: u32) -> Self {
        Self(number)
    }

    /// Its number.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl fmt::Display for ClientId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

macro_rules! instance_key {
    ($(#[$doc:meta])* $name:ident, $label:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name {
            pub(crate) instance: MapInstanceId,
            pub(crate) slot: SlabKey,
        }

        impl $name {
            /// The key of `slot` on `instance`: for a table rebuilt from a recording, never to forge a key into a live
            /// table (a key that names nothing misses).
            #[must_use]
            pub const fn from_parts(instance: MapInstanceId, slot: SlabKey) -> Self {
                Self { instance, slot }
            }

            /// The map instance it stands on.
            #[must_use]
            pub const fn instance(self) -> MapInstanceId {
                self.instance
            }

            /// Its slot in its instance's table (a recording's snapshot writes it down).
            #[must_use]
            pub const fn slab_key(self) -> SlabKey {
                self.slot
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                write!(f, concat!($label, " {} of {}"), self.slot, self.instance)
            }
        }
    };
}

instance_key!(
    /// A monster of a map instance. Its instance's and never reused: a key kept after the monster died (or the instance
    /// was dropped) misses, also once a respawn took its slot.
    MonsterKey,
    "monster"
);
instance_key!(
    /// An NPC of a map instance; never reused, as [`MonsterKey`].
    NpcKey,
    "npc"
);
instance_key!(
    /// An item lying on the ground of a map instance; never reused, as [`MonsterKey`].
    GroundKey,
    "ground item"
);
instance_key!(
    /// A companion standing on its owner's map instance ([`crate::Mate`]); never reused, as [`MonsterKey`]: a mate
    /// that leaves with its owner and comes back on the next map is a new entity with a new key.
    MateKey,
    "mate"
);

/// Anything that stands on a map instance: what events, targets and the spatial index name.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Entity {
    /// A player.
    Player(PlayerKey),
    /// A monster.
    Monster(MonsterKey),
    /// An NPC.
    Npc(NpcKey),
    /// An item on the ground.
    Ground(GroundKey),
    /// A companion of a player (a pet or a partner in its team).
    Mate(MateKey),
}

impl Entity {
    /// Its kind.
    #[must_use]
    pub const fn kind(self) -> EntityKind {
        match self {
            Self::Player(_) => EntityKind::Player,
            Self::Monster(_) => EntityKind::Monster,
            Self::Npc(_) => EntityKind::Npc,
            Self::Ground(_) => EntityKind::Ground,
            Self::Mate(_) => EntityKind::Mate,
        }
    }
}

impl fmt::Display for Entity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Player(key) => key.fmt(f),
            Self::Monster(key) => key.fmt(f),
            Self::Npc(key) => key.fmt(f),
            Self::Ground(key) => key.fmt(f),
            Self::Mate(key) => key.fmt(f),
        }
    }
}

/// The kind of an [`Entity`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EntityKind {
    /// A player.
    Player,
    /// A monster.
    Monster,
    /// An NPC.
    Npc,
    /// An item on the ground.
    Ground,
    /// A companion of a player.
    Mate,
}

impl EntityKind {
    const fn bit(self) -> u8 {
        1 << self as u8
    }
}

/// A set of entity kinds: what a spatial query ([`crate::World::within`]) looks for.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EntityKinds(u8);

impl EntityKinds {
    /// No kind.
    pub const NONE: Self = Self(0);
    /// Players.
    pub const PLAYERS: Self = Self(EntityKind::Player.bit());
    /// Monsters.
    pub const MONSTERS: Self = Self(EntityKind::Monster.bit());
    /// NPCs.
    pub const NPCS: Self = Self(EntityKind::Npc.bit());
    /// Items on the ground.
    pub const GROUND: Self = Self(EntityKind::Ground.bit());
    /// Companions.
    pub const MATES: Self = Self(EntityKind::Mate.bit());
    /// Every kind.
    pub const ALL: Self = Self(Self::PLAYERS.0 | Self::MONSTERS.0 | Self::NPCS.0 | Self::GROUND.0 | Self::MATES.0);

    /// Both sets.
    #[must_use]
    pub const fn with(self, other: Self) -> Self {
        Self(self.0 | other.0)
    }

    /// Whether `kind` is in the set.
    #[must_use]
    pub const fn contains(self, kind: EntityKind) -> bool {
        self.0 & kind.bit() != 0
    }
}

/// An entity within its instance: the kind and the slot in the kind's table (players: the shard's players table).
/// What the spatial index and the client ID index hold, so an entry fits 12 bytes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum Local {
    Player(SlabKey),
    Monster(SlabKey),
    Npc(SlabKey),
    Ground(SlabKey),
    Mate(SlabKey),
}

impl Local {
    pub(crate) const fn kind(self) -> EntityKind {
        match self {
            Self::Player(_) => EntityKind::Player,
            Self::Monster(_) => EntityKind::Monster,
            Self::Npc(_) => EntityKind::Npc,
            Self::Ground(_) => EntityKind::Ground,
            Self::Mate(_) => EntityKind::Mate,
        }
    }

    /// The entity it is on `instance`.
    pub(crate) const fn on(self, instance: MapInstanceId) -> Entity {
        match self {
            Self::Player(slot) => Entity::Player(PlayerKey(slot)),
            Self::Monster(slot) => Entity::Monster(MonsterKey { instance, slot }),
            Self::Npc(slot) => Entity::Npc(NpcKey { instance, slot }),
            Self::Ground(slot) => Entity::Ground(GroundKey { instance, slot }),
            Self::Mate(slot) => Entity::Mate(MateKey { instance, slot }),
        }
    }
}
