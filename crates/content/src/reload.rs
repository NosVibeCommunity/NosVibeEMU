//! Reload policies (plan §7.1): what a reader of content does when a new version is committed. Only the types and
//! the declarations exist in Phase 2; the machinery that applies a new version is Phase 3's.

/// A kind of content: one table of a version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContentKind {
    /// Maps and their grids ([`crate::MapDef`]).
    Map,
    /// Portals between maps ([`crate::PortalDef`]).
    Portal,
    /// The world settings ([`crate::WorldSettings`]): one document, not a table of definitions.
    World,
}

impl ContentKind {
    /// Its name in documents and messages.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Map => "map",
            Self::Portal => "portal",
            Self::World => "world",
        }
    }
}

/// What a reader does when the content it read changes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ReloadPolicy {
    /// Keeps nothing derived: every use reads the current version.
    ReadAtUse,
    /// Keeps derived state and repairs it at the commit step (its reconciler).
    Reconcile,
    /// A running activity keeps the version it started with.
    Pin,
}

/// A part of the content with a reload policy of its own: a kind, or a group of a kind's fields that live state
/// derives from differently.
///
/// The policies are the plan's (`docs/plan/phase-2.md`, "Reload policies"); a system declares every part it reads.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContentPart {
    /// A map's grid. Running map instances switch to the new grid; a player on a cell that became blocked moves to
    /// the nearest walkable cell (`tp`); the players of a removed map go to the safe map.
    MapGrid,
    /// A map's other fields (client map, name, music, flags): read where they are used.
    MapAttributes,
    /// Portals. Portal checks read the current version; players on a map whose portals changed get the new `gp` list.
    Portals,
    /// The world settings but the base speeds: read where they are used.
    WorldSettings,
    /// The base speed per class. Every player's speed is recomputed and sent again (`cond`).
    BaseSpeed,
}

impl ContentPart {
    /// Every part.
    pub const ALL: [Self; 5] = [
        Self::MapGrid,
        Self::MapAttributes,
        Self::Portals,
        Self::WorldSettings,
        Self::BaseSpeed,
    ];

    /// The kind it belongs to.
    #[must_use]
    pub const fn kind(self) -> ContentKind {
        match self {
            Self::MapGrid | Self::MapAttributes => ContentKind::Map,
            Self::Portals => ContentKind::Portal,
            Self::WorldSettings | Self::BaseSpeed => ContentKind::World,
        }
    }

    /// The policy of its readers (plan, phase 2, "Reload policies").
    #[must_use]
    pub const fn policy(self) -> ReloadPolicy {
        match self {
            Self::MapGrid | Self::Portals | Self::BaseSpeed => ReloadPolicy::Reconcile,
            Self::MapAttributes | Self::WorldSettings => ReloadPolicy::ReadAtUse,
        }
    }
}

/// A reader's declaration: it reads this part, under this policy. Systems register theirs (`game-api`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ReadDeclaration {
    /// What it reads.
    pub part: ContentPart,
    /// What it does on a change.
    pub policy: ReloadPolicy,
}

impl ReadDeclaration {
    /// Reads `part` under the part's own policy ([`ContentPart::policy`]).
    #[must_use]
    pub const fn of(part: ContentPart) -> Self {
        Self {
            part,
            policy: part.policy(),
        }
    }
}
