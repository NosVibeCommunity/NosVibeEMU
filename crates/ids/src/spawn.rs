//! Placements: [`SpawnId`] names one fixed point of a map where a monster or an NPC stands (`spawns/<map>.toml`).

use core::fmt;

/// What a placement puts on its map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum SpawnKind {
    /// A monster (`[[monster]]`).
    Monster,
    /// An NPC (`[[npc]]`).
    Npc,
}

impl SpawnKind {
    /// Its name in documents and messages: `monster`, `npc`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Monster => "monster",
            Self::Npc => "npc",
        }
    }
}

/// A placement of the content: its kind and its number, unique per kind across every map (the numbers come from the
/// data it was converted from, which numbers monster and NPC placements separately). It names the point, not the
/// monster standing on it: a monster that dies and respawns keeps its spawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SpawnId {
    kind: SpawnKind,
    number: u32,
}

impl SpawnId {
    /// The ID of a kind and number.
    #[must_use]
    pub const fn new(kind: SpawnKind, number: u32) -> Self {
        Self { kind, number }
    }

    /// A monster placement.
    #[must_use]
    pub const fn monster(number: u32) -> Self {
        Self::new(SpawnKind::Monster, number)
    }

    /// An NPC placement.
    #[must_use]
    pub const fn npc(number: u32) -> Self {
        Self::new(SpawnKind::Npc, number)
    }

    /// Its kind.
    #[must_use]
    pub const fn kind(self) -> SpawnKind {
        self.kind
    }

    /// Its number within its kind.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.number
    }
}

/// `monster 1678`, `npc 1854`.
impl fmt::Display for SpawnId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.kind.name(), self.number)
    }
}
