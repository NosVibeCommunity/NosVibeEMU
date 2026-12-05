//! [`Event`]: what happened, for the systems that subscribed to it.

use ids::{EquipSlot, ItemInstanceId, SkillVnum};
use world::{Entity, Location, MapInstanceId, MonsterKey, PlayerKey};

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
    /// A player put on an item: `slot` holds it now (a swap took the one there off; no [`Event::TakenOff`] for it).
    /// Its sheet changes; others see its new look. The inventory system emits it (`docs/spec/items/equipment.md`).
    Equipped {
        /// The player.
        player: PlayerKey,
        /// The slot.
        slot: EquipSlot,
    },
    /// A player took off the item of `slot`: the slot is empty now. Its sheet changes; others see its new look.
    TakenOff {
        /// The player.
        player: PlayerKey,
        /// The slot.
        slot: EquipSlot,
    },
    /// The values of one of a player's items changed (rarity, upgrade, lines, binding), wherever it is: a worn one
    /// changes the sheet. Emitted by what changed it (the item commands).
    ItemChanged {
        /// The player.
        player: PlayerKey,
        /// The item.
        instance: ItemInstanceId,
    },
    /// A player's tattoos changed.
    TattooChanged {
        /// The player.
        player: PlayerKey,
    },
    /// A player's level, job level or hero level changed.
    LevelChanged {
        /// The player.
        player: PlayerKey,
    },
    /// A map instance was opened (the first visitor of a cold map, a staging instance): nothing stands on it yet.
    /// Raised by the engine before the first player joins it, so what its subscribers put there (monsters and NPCs)
    /// is drawn by that player's map join (`docs/spec/monsters/entities.md` §5). Not raised for an instance a
    /// recording restores: it holds its entities already.
    InstanceOpened {
        /// The instance.
        instance: MapInstanceId,
    },
    /// A monster attacks: its AI chose the skill (`None`: its basic attack) and the target in reach. The combat system
    /// answers it (task 5.6); until then nothing does (`docs/plan/phase-5.md`, "Attack choice").
    MonsterAttacks {
        /// The attacker.
        monster: MonsterKey,
        /// Whom.
        target: Entity,
        /// The skill, `None` for the basic attack.
        skill: Option<SkillVnum>,
    },
    /// An entity took damage from another (a hit, a reflection, a periodic effect with a caster). Raised by combat
    /// (task 5.6); the monsters system reads it for a monster's attention: whoever hits a monster becomes or stays
    /// its target for the attention window (`docs/spec/monsters/ai.md` §3).
    Damaged {
        /// Who took it.
        target: Entity,
        /// Who dealt it.
        attacker: Entity,
    },
    /// A monster leaves its map instance for good: it died (task 5.6 sends `die` first) or was taken away. The monsters
    /// system takes it off the instance, tells the instance (`out`) and, when `respawn` holds and it stands for a
    /// placement, lists the placement's respawn after its respawn time (`docs/spec/monsters/entities.md` §5).
    DespawnMonster {
        /// The monster.
        monster: MonsterKey,
        /// Whether its placement comes back after its respawn time.
        respawn: bool,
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
            Self::Equipped { .. } => EventKind::Equipped,
            Self::TakenOff { .. } => EventKind::TakenOff,
            Self::ItemChanged { .. } => EventKind::ItemChanged,
            Self::TattooChanged { .. } => EventKind::TattooChanged,
            Self::LevelChanged { .. } => EventKind::LevelChanged,
            Self::InstanceOpened { .. } => EventKind::InstanceOpened,
            Self::MonsterAttacks { .. } => EventKind::MonsterAttacks,
            Self::Damaged { .. } => EventKind::Damaged,
            Self::DespawnMonster { .. } => EventKind::DespawnMonster,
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
    /// [`Event::Equipped`].
    Equipped,
    /// [`Event::TakenOff`].
    TakenOff,
    /// [`Event::ItemChanged`].
    ItemChanged,
    /// [`Event::TattooChanged`].
    TattooChanged,
    /// [`Event::LevelChanged`].
    LevelChanged,
    /// [`Event::InstanceOpened`].
    InstanceOpened,
    /// [`Event::MonsterAttacks`].
    MonsterAttacks,
    /// [`Event::Damaged`].
    Damaged,
    /// [`Event::DespawnMonster`].
    DespawnMonster,
}

impl EventKind {
    /// Every kind.
    pub const ALL: [Self; 14] = [
        Self::EnteredWorld,
        Self::JoinedMap,
        Self::LeftMap,
        Self::LeavingWorld,
        Self::Linked,
        Self::Equipped,
        Self::TakenOff,
        Self::ItemChanged,
        Self::TattooChanged,
        Self::LevelChanged,
        Self::InstanceOpened,
        Self::MonsterAttacks,
        Self::Damaged,
        Self::DespawnMonster,
    ];

    /// Its position in [`EventKind::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}
