//! [`Event`]: what happened, for the systems that subscribed to it.

use world::{Location, MapInstanceId, PlayerKey};

/// Something that happened in a shard. The engine raises the lifecycle events at fixed points of its sequences
/// (`docs/spec/world/runtime.md`, "Sequences") and runs their subscribers there and then; an event a system emits
/// ([`crate::Ctx::emit`]) runs its subscribers after the handler that emitted it returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A player entered the world: after its world entry and its first map join.
    EnteredWorld {
        /// The player.
        player: PlayerKey,
    },
    /// A player arrived on a map instance: it stands there, and the map join slots were sent to it.
    JoinedMap {
        /// The player.
        player: PlayerKey,
    },
    /// A player left a map instance: it no longer stands there (a map change, leaving the world, a failed instance).
    LeftMap {
        /// The player.
        player: PlayerKey,
        /// Where it stood.
        from: Location,
    },
    /// A player is leaving the world: still in the players table, on no map.
    LeavingWorld {
        /// The player.
        player: PlayerKey,
    },
    /// The players of two open instances see each other from now on: a commit linked their maps, and the engine's
    /// reconcile of the link runs (`docs/spec/content/reload.md` §5). Each side is to be drawn to the other, as a join
    /// across a link draws it. Raised once per pair of instances.
    Linked {
        /// One instance.
        instance: MapInstanceId,
        /// The instance now linked to it.
        linked: MapInstanceId,
    },
}

impl Event {
    /// Its kind, which subscriptions name.
    #[must_use]
    pub const fn kind(&self) -> EventKind {
        match self {
            Self::EnteredWorld { .. } => EventKind::EnteredWorld,
            Self::JoinedMap { .. } => EventKind::JoinedMap,
            Self::LeftMap { .. } => EventKind::LeftMap,
            Self::LeavingWorld { .. } => EventKind::LeavingWorld,
            Self::Linked { .. } => EventKind::Linked,
        }
    }
}

/// The kind of an [`Event`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum EventKind {
    /// [`Event::EnteredWorld`].
    EnteredWorld,
    /// [`Event::JoinedMap`].
    JoinedMap,
    /// [`Event::LeftMap`].
    LeftMap,
    /// [`Event::LeavingWorld`].
    LeavingWorld,
    /// [`Event::Linked`].
    Linked,
}

impl EventKind {
    /// Every kind.
    pub const ALL: [Self; 5] = [
        Self::EnteredWorld,
        Self::JoinedMap,
        Self::LeftMap,
        Self::LeavingWorld,
        Self::Linked,
    ];

    /// Its position in [`EventKind::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}
