//! Reload policies (plan §7.1, `docs/spec/content/reload.md` §3): the parts of the content, and what a reader of a
//! part does when a new version is committed. The policy is the reader's, not the part's (decision D37): a reader that
//! keeps state derived from a part declares `Reconcile` and registers the reconciler; one that keeps nothing declares
//! `ReadAtUse`. Readers declare their parts with [`crate::declare_reads!`].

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

/// A part of the content: a kind, or a group of a kind's fields that live state derives from differently. Each reader
/// declares every part it reads, with its own policy ([`ReadDeclaration`]); what a change of each part does to the
/// live world is in `docs/spec/content/reload.md` §2 and `docs/plan/phase-3.md`, "Every kind and what a reload does
/// to it".
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ContentPart {
    /// A map's grid and the client map it is drawn as (a changed client map changes both: decision D36); the maps
    /// that exist.
    MapGrid,
    /// A map's name, music, flags and linked map.
    MapAttributes,
    /// Portals.
    Portals,
    /// The world settings but the base speeds.
    WorldSettings,
    /// The base speed per class.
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

    /// Its name in reports: `map grid`, `map attributes`, `portals`, `world settings`, `base speed`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::MapGrid => "map grid",
            Self::MapAttributes => "map attributes",
            Self::Portals => "portals",
            Self::WorldSettings => "world settings",
            Self::BaseSpeed => "base speed",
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

/// Whether no part is declared twice: checked at compile time by [`crate::declare_reads!`].
#[must_use]
pub const fn distinct_parts(reads: &[ReadDeclaration]) -> bool {
    let mut i = 0;
    while i < reads.len() {
        let mut j = i + 1;
        while j < reads.len() {
            if reads[i].part as u8 == reads[j].part as u8 {
                return false;
            }
            j += 1;
        }
        i += 1;
    }
    true
}

/// Whether `reads` declares `part`, to be read at the current version (`ReadAtUse` or `Reconcile`) when `pinned` is
/// false, or at a pinned one (`Pin`) when it is true.
#[must_use]
pub const fn declares(reads: &[ReadDeclaration], part: ContentPart, pinned: bool) -> bool {
    let mut i = 0;
    while i < reads.len() {
        if reads[i].part as u8 == part as u8 {
            return matches!(reads[i].policy, ReloadPolicy::Pin) == pinned;
        }
        i += 1;
    }
    false
}
