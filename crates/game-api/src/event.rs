//! [`Event`]: what happened, for the systems that subscribed to it.

use ids::{CardId, EquipSlot, ItemInstanceId, Pocket, SkillVnum};
use world::{CompanionRef, Entity, Location, MapInstanceId, MateKey, MonsterKey, NpcKey, PlayerKey};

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
    /// An entity took damage from another (a hit, a reflection, a periodic effect with a caster). Raised by combat's
    /// damage path after the HP changed (`docs/spec/combat/hits.md` §2), also for a hit that killed (then followed by
    /// [`Event::Died`]); also, with 0 HP, for a monster pulled by a skill (`docs/spec/combat/buffs.md` §6: the puller
    /// becomes its target). The monsters system reads it for a monster's attention: whoever hits a monster becomes or
    /// stays its target for the attention window (`docs/spec/monsters/ai.md` §3).
    Damaged {
        /// Who took it.
        target: Entity,
        /// Who dealt it.
        attacker: Entity,
        /// The HP it lost (0 for a hit that landed for nothing: a miss is no damage and raises nothing).
        amount: u32,
    },
    /// An entity's HP reached 0 (`docs/spec/combat/death.md`). Raised by combat's damage path once per death, after
    /// the `Damaged` of the killing hit. A monster still stands on its instance with 0 HP and its attackers' damage
    /// record (`hits.md` §5) while the subscribers run: [`Event::DespawnMonster`] follows in the same step. A player
    /// stays in the world, dead, until it revives ([`Event::Revived`]).
    Died {
        /// Who died.
        entity: Entity,
        /// Who dealt the killing hit; `None` for damage without a dealer (a game master's kill of nobody's, a
        /// periodic effect without a caster).
        killer: Option<Entity>,
        /// A monster's first damager (the first of its attackers that dealt it damage; experience and drop ownership:
        /// `hits.md` §5); `None` for a player, or a monster nobody damaged.
        first_damager: Option<Entity>,
    },
    /// A dead player came back to life (`docs/spec/combat/death.md` §3): it stands where it revived with its HP and
    /// MP set, `revive` was broadcast. Raised by combat.
    Revived {
        /// The player.
        player: PlayerKey,
    },
    /// A player's learned skills changed (learned, forgotten): the sheet's passive source changes (the stats system
    /// rebuilds it), `ski` was sent again. Raised by combat (`docs/spec/combat/skills.md` §1).
    SkillsChanged {
        /// The player.
        player: PlayerKey,
    },
    /// Asks combat's heal path to give an entity HP and MP (a buff's periodic heal, a proc, a game master's heal):
    /// clamped to its maxima, nothing for the dead (`hits.md` §3). Raised by any system; combat answers it.
    HealRequested {
        /// Who is healed.
        target: Entity,
        /// HP to give.
        hp: u32,
        /// MP to give.
        mp: u32,
        /// Who heals, if anyone.
        healer: Option<Entity>,
    },
    /// Asks combat's damage path to take HP from an entity outside a hit (a buff's periodic damage, a reflection, a
    /// proc's damage): `Damaged` and, at 0 HP, `Died` follow as for a hit (`hits.md` §2). Raised by any system; combat
    /// answers it.
    DamageRequested {
        /// Who takes it.
        target: Entity,
        /// Who deals it, if anyone (the kill credit and the monster's attention follow it).
        attacker: Option<Entity>,
        /// The HP to take.
        amount: u32,
    },
    /// Asks the buffs system to put a card on an entity (a skill's or a proc's card, a game master's `buff.apply`):
    /// its group, level and the debuff resistance decide whether it lands, refreshes, replaces or stacks
    /// (`docs/spec/combat/buffs.md` §2). Raised by any system; the buffs system answers it.
    CardApplied {
        /// Who gets it.
        target: Entity,
        /// The card.
        card: CardId,
        /// Who cast it, if anyone (its level resolves the card's values; its periodic damage is dealt in its name).
        caster: Option<Entity>,
        /// The level its values resolve with: the caster's.
        level: u8,
        /// It lasts while its target stays transformed, not for the card's duration: no end, kept on death, ended
        /// on turning back (a card's wings, D114). Only for a transformed player; `false` for every other card.
        while_transformed: bool,
        /// It lasts while the companion that grants it stays (a team pet's owner buffs, a transformed partner's card
        /// buff): no end, kept on death and on a specialist change, ended by the companions system. Only for a
        /// player; `false` for every other card.
        while_companion: bool,
    },
    /// Asks the buffs system to end a card's buff on an entity (a partner turning back ends its owner's card buff, a
    /// pet leaving the team ends its owner's buffs: task 6.5): `bf` with time 0, [`Event::BuffsChanged`]; nothing when
    /// it holds none. Raised by any system; the buffs system answers it.
    CardEndRequested {
        /// Whose.
        target: Entity,
        /// The card.
        card: CardId,
    },
    /// An entity's running buffs changed (one applied, refreshed, replaced, ended or removed): a player's sheet has a
    /// new `buff` source (the stats system rebuilds it), a monster's overlay was rebuilt. Raised by the buffs system
    /// (`docs/spec/combat/buffs.md`).
    BuffsChanged {
        /// Whose.
        entity: Entity,
    },
    /// A player transformed with its worn specialist card: [`world::Player::specialist`] holds the transformation. The
    /// specialists system raises it after its own packets (`docs/spec/specialists/transformation.md` §3); presence
    /// shows the look to the instance, the stats system rebuilds the sheet with the card, combat swaps the skill list.
    Transformed {
        /// The player.
        player: PlayerKey,
    },
    /// A player turned back from its specialist card: [`world::Player::specialist`] is `None` again (`sl 0`, both
    /// point pools empty, the card taken off, an abort action, a reload). Raised by the specialists system, followed
    /// as [`Event::Transformed`] is. Not raised when a player leaves the world transformed: it is dropped silently.
    TurnedBack {
        /// The player.
        player: PlayerKey,
    },
    /// Asks the specialists system to turn a transformed player back (an effect's `AbortTransformation`, a game
    /// master): nothing for one not transformed. Raised by any system; the specialists system answers it.
    TurnBackRequested {
        /// The player.
        player: PlayerKey,
    },
    /// A companion stands on its owner's map instance as `mate`: it came along with its owner's map join, joined
    /// the team there, or came back. Raised by the companions system after the instance was told (`in 2`); the stats
    /// system builds its sheet (task 6.5). Its record is [`world::World::mate_record`]'s.
    MateJoined {
        /// The mate.
        mate: MateKey,
    },
    /// A companion's record changed in what its sheet or its windows show (its level, its definition, its team
    /// mark), or it was added or removed (`companion` then names no record): the stats system rebuilds a mate's sheet
    /// (task 6.5); the companions system sends the windows. Raised by what changed it.
    CompanionChanged {
        /// The owner.
        player: PlayerKey,
        /// The companion.
        companion: CompanionRef,
    },
    /// Asks combat to land a companion's attack or skill (`docs/spec/companions/combat.md` §2): the system that took
    /// the client's order checked it (`suctl`, `u_pet`, `u_ps`: its mate alive and its owner's, the target an enemy,
    /// or an ally for a skill that buffs allies, within reach, cooldowns and costs; a dash moved the mate); combat
    /// lands it by what the skill affects (one path for every caster, D120): a hit through the pipeline, a debuff
    /// without damage, a buff on the ally; `su` to the instance. The target is checked again (alive, on the mate's
    /// instance).
    MateAttacks {
        /// The attacker.
        mate: MateKey,
        /// Whom.
        target: Entity,
        /// The skill, `None` for its basic attack.
        skill: Option<SkillVnum>,
        /// A partner card skill's rank (1 to 7, D123), 0 for any other attack.
        rank: u8,
        /// The scale of the skill's effect amounts at that rank (`companions.toml` `[partner_cards].ranks`; 1 for
        /// any other attack): combat applies it to the skill's amounts for this hit.
        scale: content::Decimal,
        /// The hit effect a basic attack shows instead of its monster's (a transformed partner's card's, D123);
        /// `None`: its monster's.
        effect: Option<i32>,
        /// The cell a dash landed the mate on (its `su` names it); `None` for any other attack.
        dash: Option<content::CellPos>,
    },
    /// A companion's progress changed in play (task 6.6): its experience by a kill (`levels` gained, its level and
    /// loyalty raised already), or a partner card's agility. Raised by the rewards system after it changed the record;
    /// the companions system shows it: its window again, and for a level up its sheet rebuilt, its HP and MP full,
    /// its skills' cooldowns reset, the level-up effects and message (`docs/spec/companions/combat.md` §3).
    CompanionProgressed {
        /// The owner.
        player: PlayerKey,
        /// The companion.
        companion: CompanionRef,
        /// The levels it gained (0: its experience or agility only).
        levels: u8,
    },
    /// A partner put on or took off an item (`wear`, `wear_pc` or `remove` with its number): its places in its
    /// owner's inventory changed. The inventory system raises it after its own packets
    /// (`docs/spec/items/equipment.md` §6); the companions system rebuilds the partner's sheet when it stands on a map
    /// and sends its window (task 6.5).
    PartnerGearChanged {
        /// The owner.
        player: PlayerKey,
        /// The partner.
        partner: CompanionRef,
    },
    /// A game master turned invisible or visible again (`player.invisible`): the presence system already took it off
    /// or drew it again for the others of its map; the systems that draw what it brings with it (its mates) do the same
    /// (`docs/spec/world/visibility.md` §4).
    VisibilityChanged {
        /// The player.
        player: PlayerKey,
        /// Whether it is invisible now.
        invisible: bool,
    },
    /// A game master changed a player's class (`player.class`): its class, and its job level and hair style when it
    /// became an adventurer, are set. The stats system rebuilds the sheet, combat resets the skills and quick bar,
    /// presence draws the new look (`docs/spec/toolkit/commands.md`, `player.class`).
    ClassChanged {
        /// The player.
        player: PlayerKey,
    },
    /// A player talked to an NPC: the npcs system answered its `npc_req` with the NPC's dialog (D131). For the talk
    /// objectives of quests (Phase 9).
    NpcTalked {
        /// The player.
        player: PlayerKey,
        /// The NPC.
        npc: NpcKey,
    },
    /// A system other than the inventory changed what a pocket slot holds (a shop's purchase or sale, a craft): the
    /// inventory sends the slot as it is now (`ivn`). Raised by the shops system (task 7.4).
    PocketSlotChanged {
        /// The player.
        player: PlayerKey,
        /// The pocket.
        pocket: Pocket,
        /// The slot.
        slot: u8,
    },
    /// A system other than combat learned or forgot skills of a player (the skill shop, task 7.4): combat sends `ski`
    /// again and raises [`Event::SkillsChanged`].
    SkillsTaught {
        /// The player.
        player: PlayerKey,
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
    /// A player's social options (`gop`) changed (D158).
    OptionChanged {
        /// The player.
        player: PlayerKey,
    },
    /// A player toggled group loot sharing (`gop 8`, D158/D161): handled by the groups system.
    GroupSharingRequested {
        /// The player.
        player: PlayerKey,
        /// `true` for `ByOrder` (`gop 8 1`), `false` for `Everyone` (`gop 8 0`).
        by_order: bool,
    },
    /// A player's family changed what the shard caches of it (`world::social::FamilySummary`: joined, left, a rank,
    /// the level, an upgrade, the family rules reloaded; task 8.5): its stat sheet and its companions' are rebuilt.
    FamilyChanged {
        /// The player.
        player: PlayerKey,
    },
    /// An item upgrade succeeded (task 8.5: the family history logs equipment above +4 and specialist cards above
    /// +7).
    Upgraded {
        /// The player.
        player: PlayerKey,
        /// The item.
        vnum: ids::ItemVnum,
        /// Its upgrade now.
        upgrade: u8,
        /// A specialist card (else equipment).
        specialist: bool,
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
            Self::MateAttacks { .. } => EventKind::MateAttacks,
            Self::Damaged { .. } => EventKind::Damaged,
            Self::DespawnMonster { .. } => EventKind::DespawnMonster,
            Self::Died { .. } => EventKind::Died,
            Self::Revived { .. } => EventKind::Revived,
            Self::SkillsChanged { .. } => EventKind::SkillsChanged,
            Self::HealRequested { .. } => EventKind::HealRequested,
            Self::DamageRequested { .. } => EventKind::DamageRequested,
            Self::CardApplied { .. } => EventKind::CardApplied,
            Self::CardEndRequested { .. } => EventKind::CardEndRequested,
            Self::BuffsChanged { .. } => EventKind::BuffsChanged,
            Self::Transformed { .. } => EventKind::Transformed,
            Self::TurnedBack { .. } => EventKind::TurnedBack,
            Self::TurnBackRequested { .. } => EventKind::TurnBackRequested,
            Self::MateJoined { .. } => EventKind::MateJoined,
            Self::CompanionChanged { .. } => EventKind::CompanionChanged,
            Self::CompanionProgressed { .. } => EventKind::CompanionProgressed,
            Self::PartnerGearChanged { .. } => EventKind::PartnerGearChanged,
            Self::VisibilityChanged { .. } => EventKind::VisibilityChanged,
            Self::ClassChanged { .. } => EventKind::ClassChanged,
            Self::NpcTalked { .. } => EventKind::NpcTalked,
            Self::PocketSlotChanged { .. } => EventKind::PocketSlotChanged,
            Self::SkillsTaught { .. } => EventKind::SkillsTaught,
            Self::OptionChanged { .. } => EventKind::OptionChanged,
            Self::GroupSharingRequested { .. } => EventKind::GroupSharingRequested,
            Self::FamilyChanged { .. } => EventKind::FamilyChanged,
            Self::Upgraded { .. } => EventKind::Upgraded,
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
    /// [`Event::MateAttacks`].
    MateAttacks,
    /// [`Event::Damaged`].
    Damaged,
    /// [`Event::DespawnMonster`].
    DespawnMonster,
    /// [`Event::Died`].
    Died,
    /// [`Event::Revived`].
    Revived,
    /// [`Event::SkillsChanged`].
    SkillsChanged,
    /// [`Event::HealRequested`].
    HealRequested,
    /// [`Event::DamageRequested`].
    DamageRequested,
    /// [`Event::CardApplied`].
    CardApplied,
    /// [`Event::CardEndRequested`].
    CardEndRequested,
    /// [`Event::BuffsChanged`].
    BuffsChanged,
    /// [`Event::Transformed`].
    Transformed,
    /// [`Event::TurnedBack`].
    TurnedBack,
    /// [`Event::TurnBackRequested`].
    TurnBackRequested,
    /// [`Event::MateJoined`].
    MateJoined,
    /// [`Event::CompanionChanged`].
    CompanionChanged,
    /// [`Event::CompanionProgressed`].
    CompanionProgressed,
    /// [`Event::PartnerGearChanged`].
    PartnerGearChanged,
    /// [`Event::VisibilityChanged`].
    VisibilityChanged,
    /// [`Event::ClassChanged`].
    ClassChanged,
    /// [`Event::NpcTalked`].
    NpcTalked,
    /// [`Event::PocketSlotChanged`].
    PocketSlotChanged,
    /// [`Event::SkillsTaught`].
    SkillsTaught,
    /// [`Event::OptionChanged`].
    OptionChanged,
    /// [`Event::GroupSharingRequested`].
    GroupSharingRequested,
    /// [`Event::FamilyChanged`].
    FamilyChanged,
    /// [`Event::Upgraded`].
    Upgraded,
}

impl EventKind {
    /// Every kind.
    pub const ALL: [Self; 39] = [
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
        Self::MateAttacks,
        Self::Damaged,
        Self::DespawnMonster,
        Self::Died,
        Self::Revived,
        Self::SkillsChanged,
        Self::HealRequested,
        Self::DamageRequested,
        Self::CardApplied,
        Self::CardEndRequested,
        Self::BuffsChanged,
        Self::Transformed,
        Self::TurnedBack,
        Self::TurnBackRequested,
        Self::MateJoined,
        Self::CompanionChanged,
        Self::CompanionProgressed,
        Self::PartnerGearChanged,
        Self::VisibilityChanged,
        Self::ClassChanged,
        Self::NpcTalked,
        Self::PocketSlotChanged,
        Self::SkillsTaught,
        Self::OptionChanged,
        Self::GroupSharingRequested,
        Self::FamilyChanged,
        Self::Upgraded,
    ];

    /// Its position in [`EventKind::ALL`].
    #[must_use]
    pub const fn index(self) -> usize {
        self as usize
    }
}
