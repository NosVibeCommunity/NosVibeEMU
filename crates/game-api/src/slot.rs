//! The entry sequence (D27): two ordered lists of slots, filled by the systems.
//!
//! The order of each list is the order the reference server sends in (character load: its initial map join; map
//! join: the join information it sends the joiner), so the client receives what it expects whatever order the systems
//! registered in. A system registers one contributor per slot it fills; a slot without one sends nothing. Which slots
//! the client needs filled, or filled with an empty form, is settled on the live rung (`docs/spec/world/entry.md`).

/// A slot of the world entry: sent once per login, before the first map join.
///
/// Source: reference server, character load, initial map join (its order; the packets are named in the spec).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum WorldEntrySlot {
    /// The skill list.
    SkillList,
    /// Time-space records.
    TimeSpaceRecords,
    /// Reputation and dignity.
    Reputation,
    /// Passive effects.
    PassiveEffects,
    /// Titles.
    Titles,
    /// The view range.
    ViewRange,
    /// Inventory extensions.
    InventoryExtensions,
    /// Static bonuses.
    StaticBonuses,
    /// The miniland's private information.
    Miniland,
    /// The faction.
    Faction,
    /// The message under the chat.
    ChatNotice,
    /// Specialist card holders and pets.
    Companions,
    /// The inventory.
    Inventory,
    /// The gold.
    Gold,
    /// Rankings (compliments, reputation, points).
    Rankings,
    /// Specialist points.
    SpecialistPoints,
    /// The family.
    Family,
    /// The quick list (skill and item bar).
    QuickList,
}

impl WorldEntrySlot {
    /// Every slot, in the order sent.
    pub const ALL: [Self; 18] = [
        Self::SkillList,
        Self::TimeSpaceRecords,
        Self::Reputation,
        Self::PassiveEffects,
        Self::Titles,
        Self::ViewRange,
        Self::InventoryExtensions,
        Self::StaticBonuses,
        Self::Miniland,
        Self::Faction,
        Self::ChatNotice,
        Self::Companions,
        Self::Inventory,
        Self::Gold,
        Self::Rankings,
        Self::SpecialistPoints,
        Self::Family,
        Self::QuickList,
    ];
}

/// A slot of the map join: sent to the joiner on every map change, after it stands on the new map.
///
/// Source: reference server, map join, the join information sent to the joiner (its order). It sends the players
/// present before the map's entity packets, and those in the order portals, monsters, drops, NPCs; the portals here
/// stay before the players (Phase 2's order, which the client draws alike: `docs/spec/world/entry.md` §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MapJoinSlot {
    /// The character's identity (`c_info`).
    CharacterInfo,
    /// Its look (`c_mode`).
    CharacterMode,
    /// Its equipment (`equip`).
    Equipment,
    /// Its levels and experience (`lev`).
    Level,
    /// Its hit and mana points (`stat`).
    Stats,
    /// The map and the cell it stands on, and the music (`at`).
    At,
    /// Its family (`gidx`).
    FamilyId,
    /// Its conditions: speed, whether it may move and attack (`cond`).
    Condition,
    /// Its title (`tit`).
    Title,
    /// Its equipment effects (`eq`).
    EquipmentLook,
    /// The map's name (`c_map`).
    MapName,
    /// Its statistics sheet (`sc`).
    StatSheet,
    /// Time-space progress (`rsfp`).
    TimeSpaceProgress,
    /// Its fairy (`pairy`).
    Fairy,
    /// Its mini-pet.
    MiniPet,
    /// Its constant effects.
    ConstantEffects,
    /// The camera zoom.
    Zoom,
    /// Its party and companions.
    Party,
    /// Act 6 information.
    Act6,
    /// The map's design objects.
    MapObjects,
    /// The portals of the map (`gp` each).
    Portals,
    /// The other players on the map (`in` each).
    Players,
    /// The mates on the map (`in 2` each), the joiner's team placed next to it first, then its own mates' control,
    /// conditions and the party list (`ctl`, `cond`, `pst`, `pinit`) (`docs/spec/companions/entities.md` §3).
    Mates,
    /// The monsters of the map (`in 3` each).
    Monsters,
    /// The items on the ground of the map (`in 9` each).
    GroundItems,
    /// The NPCs of the map (`in 2` each).
    Npcs,
}

impl MapJoinSlot {
    /// Every slot, in the order sent.
    pub const ALL: [Self; 26] = [
        Self::CharacterInfo,
        Self::CharacterMode,
        Self::Equipment,
        Self::Level,
        Self::Stats,
        Self::At,
        Self::FamilyId,
        Self::Condition,
        Self::Title,
        Self::EquipmentLook,
        Self::MapName,
        Self::StatSheet,
        Self::TimeSpaceProgress,
        Self::Fairy,
        Self::MiniPet,
        Self::ConstantEffects,
        Self::Zoom,
        Self::Party,
        Self::Act6,
        Self::MapObjects,
        Self::Portals,
        Self::Players,
        Self::Mates,
        Self::Monsters,
        Self::GroundItems,
        Self::Npcs,
    ];

    /// Whether the slot draws entities of the map (portals; mates, monsters, NPCs and drops) rather than the joiner
    /// itself or the other players: the slots the engine sends again after a `mapclear` (`Request::RefreshEntities`).
    ///
    /// Source: reference server, a map's entity packets (the list its map clear sends again: each portal's `gp`, then
    /// monsters, drops and NPCs, never a player). Mates are ours: a `mapclear` takes every `in 2` entity off the
    /// client, so each player is sent the mates again (per player: its own team's control packets with them).
    #[must_use]
    pub const fn is_entity(self) -> bool {
        matches!(
            self,
            Self::Portals | Self::Mates | Self::Monsters | Self::GroundItems | Self::Npcs
        )
    }

    /// Whether an entity slot draws the same packets for every player of the instance (monsters, ground items, NPCs;
    /// not portals, which a player's side may hide): a redraw runs it once for the whole instance, and its contributor
    /// sends through [`crate::Ctx::send_listing`], so each packet is written once, not once per player. These slots
    /// come last, so every player still gets its own entity slots first.
    #[must_use]
    pub const fn is_shared(self) -> bool {
        matches!(self, Self::Monsters | Self::GroundItems | Self::Npcs)
    }
}
