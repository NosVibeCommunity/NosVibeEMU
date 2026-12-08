//! The live world of one shard: map instances and their lifecycle, the players table, timers, [`GameTime`], the
//! seeded generator, per-session output buffers and audiences, the players' items ([`items`]) and the shard's item
//! numbers, and estimators of what they cost in memory (`docs/spec/world/runtime.md`).
//!
//! Data and operations, no dispatch: the `shard` crate decides what happens when, systems (through `game-api`) what it
//! means. Deterministic (`AGENTS.md` §1.6): time and randomness come from outside ([`GameTime`], [`Rng`]), every
//! collection has a fixed order, and nothing here reads a clock, a file or the network.
//!
//! A player's pets and partners are records on it ([`Companions`]); a team member stands on its owner's instance as a
//! [`Mate`] (`docs/spec/companions/entities.md`).
//!
//! Each map instance holds its monsters, NPCs, ground items and mates ([`Monster`], [`Npc`], [`GroundItem`], [`Mate`]), the client ID
//! counter they are numbered from, the respawns due and a spatial index of everything on it, players included
//! ([`World::within`]); monsters of one kind share one stat sheet ([`MonsterSheets`]) (`docs/spec/monsters/entities.md`).
//! Paths on the grid ([`path`]) search with scratch space the world keeps for its shard ([`World::search_path`]).

mod attackers;
mod cells;
mod companions;
mod effects;
mod entity;
mod fight;
pub mod gm;
mod ground;
mod instance;
mod interaction;
pub mod items;
mod mate_content;
mod mates;
mod monsters;
mod npcs;
mod output;
pub mod path;
mod player;
mod population;
mod progress;
mod rng;
mod sheets;
mod slab;
pub mod social;
mod spatial;
mod specialist;
mod time;
mod timers;
mod world;

pub use attackers::{ATTACKERS, Attacker, Attackers};
pub use cells::{
    LANDING_RADIUS, first_open_cell, landing_cell, nearest_walkable_cell, random_open_cell, random_walkable_cell,
};
pub use companions::{
    AutoRevive, COMPANION_SKILLS, Companion, CompanionBar, CompanionError, CompanionKind, CompanionLive, CompanionRef,
    Companions, MateLimits, MateRevival, TeamDelay,
};
pub use effects::{Buff, BuffEffect, Effects, MS_PER_INTERVAL};
pub use entity::{ClientId, Entity, EntityKind, EntityKinds, GroundKey, MateKey, MonsterKey, NpcKey};
pub use fight::{Aim, Cast, Cooldown, Fight, HitLog, TRACE_HITS};
pub use gm::{GmOverride, GmOverrideKind, GmOverrides, PlayerOverrides};
pub use ground::{GroundItem, NewGroundItem};
pub use instance::{INLINE_PLAYERS, Lifecycle, MapInstance, MapInstanceId};
pub use interaction::{
    BAZAAR_THROTTLES, ForcedOutcome, HeldAnswer, Interaction, MAX_FORCED, OpenWindow, TradeItem, TradeSide, WindowKind,
};
pub use mate_content::MateContent;
pub use mates::{Mate, MateFight, NewMate};
pub use monsters::{Ai, AiState, Monster, MonsterCast, NewMonster};
pub use npcs::{NewNpc, Npc};
pub use output::{Audience, Flushed, OUTPUT_KEEP, OUTPUT_LIMIT, OUTPUT_SHRINKS_PER_FLUSH};
pub use player::{
    Appearance, CharacterStats, Levels, Location, NewPlayer, Player, PlayerFlags, PlayerKey, Role, START_DIRECTION,
    SaveState, SessionId, Walk,
};
pub use population::{PopulationLayout, Respawn};
pub use progress::{
    BuffRecord, Earned, GoldEvent, GoldRefused, MAX_ADDITIONAL_POINTS, MAX_GOLD, MAX_NORMAL_POINTS, Medal,
    PendingGoldEvent, PointPool, Progress, ProgressRecord, QUICK_BARS, QUICK_SLOTS, QuickEntry, START_OPTIONS,
    SavedBuff, Social, Standing,
};
pub use rng::Rng;
pub use rules::stats::MonsterSheet;
pub use sheets::MonsterSheets;
pub use slab::{Slab, SlabKey, SlabLayoutError};
pub use spatial::BUCKET;
pub use specialist::{CARD_SKILLS, CardSkills, Transformation};
pub use time::GameTime;
pub use timers::{TimerKey, Timers};
pub use world::{Joined, Left, World, WorldError};
