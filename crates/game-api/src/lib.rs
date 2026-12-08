//! What a system sees: the [`Ctx`] it runs in, the [`Event`]s it receives and the [`Request`]s it makes, and how it
//! registers its handlers, slots of the entry sequence, commands, content declarations and reconcilers
//! ([`Registrar`]).
//!
//! Systems talk to each other only through these events and traits; the `shard` crate runs them
//! (`docs/spec/world/runtime.md`). Deterministic (`AGENTS.md` §1.6).
//!
//! A system crate has one entry point, which the `game` crate calls:
//!
//! ```
//! use game_api::{Ctx, PacketError, PlayerKey, Registrar, WorldEntrySlot};
//!
//! content::declare_reads!(
//!     /// What the system reads.
//!     pub struct Reads { WorldSettings: ReadAtUse }
//! );
//!
//! pub fn register(r: &mut Registrar<'_>) {
//!     r.reads::<Reads>();
//!     r.packet("walk", walk);
//!     r.world_entry(WorldEntrySlot::Gold, send_gold);
//! }
//!
//! fn walk(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
//!     // decode with `game_api::decode::<Walk>(line)?`, check, then act through `ctx`
//!     let rules = ctx.view::<Reads>().world().walk();
//!     # let _ = (rules, player, line);
//!     Ok(())
//! }
//!
//! fn send_gold(ctx: &mut Ctx<'_>, player: PlayerKey) {
//!     ctx.send_text(player, "gold 0 0");
//! }
//!
//! let mut builder = game_api::RegistryBuilder::new();
//! builder.add("example", register);
//! let registry = builder.build().unwrap();
//! assert!(registry.packet("walk").is_some());
//! ```

mod command;
mod ctx;
mod event;
mod pin;
mod reconcile;
mod registry;
mod request;
mod slot;
mod timer;

pub mod listing;
pub mod party;
pub mod search;
pub mod skills;
pub mod stash;

pub use command::{
    Access, Args, BadArg, Caller, ChatForm, ChatList, CommandCall, CommandError, CommandHandler, CommandSpec, Param,
    ParamKind, Reach, SettledAnswer, is_command_name,
};
pub use ctx::{Busy, Ctx, CtxParts, EntityError, Hold, MoveError, NpcRefused, Outgoing, Queue, QueueMark};
pub use event::{Event, EventKind};
pub use pin::{Pin, PinKey, Pins};
/// The realm's contract (D153–D156): what systems ask the realm and what it answers. Systems name it through here
/// (`docs/architecture/crate-graph.md`: a system depends on `game-api`, not on `realm`).
pub use realm::msg as realm;
pub use reconcile::{Checker, EngineReads, Reconciler, ReconcilerEntry};
pub use registry::{
    Arrival, ENGINE, EventHandler, GuriHandler, ItemInfoHandler, ItemUseCall, ItemUseHandler, ItemUseKey, ItemUsed,
    NpcRun, NpcRunCall, NpcRunHandler, PacketEntry, PacketError, PacketHandler, PlacementHandler, RealmAnswerHandler,
    Register, Registered, Registrar, Registry, RegistryBuilder, RegistryError, RegistryErrors, SlotContributor,
    TickHandler,
};
pub use request::{DisconnectReason, Request};
pub use slot::{MapJoinSlot, WorldEntrySlot};
pub use timer::{Scheduled, SystemTimer, TimerEdits, TimerHandler, TimerTarget};

/// The `world` types a system names. Systems depend on `game-api`, not on `world` (`docs/architecture/crate-graph.md`),
/// so the vocabulary of [`Ctx`] (players, map instances, audiences, time, the generator) is re-exported here.
pub use world::{
    ATTACKERS, AiState, Aim, Appearance, Attacker, Attackers, Audience, AutoRevive, BAZAAR_THROTTLES, Buff, BuffEffect,
    BuffRecord, CARD_SKILLS, COMPANION_SKILLS, CardSkills, Cast, CharacterStats, ClientId, Companion, CompanionBar,
    CompanionError, CompanionKind, CompanionLive, CompanionRef, Companions, Cooldown, Earned, Effects, Entity,
    EntityKind, EntityKinds, Fight, ForcedOutcome, GameTime, GmOverride, GmOverrideKind, GmOverrides, GoldRefused,
    GroundItem, GroundKey, HeldAnswer, HitLog, Interaction, Levels, Location, MAX_ADDITIONAL_POINTS, MAX_FORCED,
    MAX_GOLD, MAX_NORMAL_POINTS, MS_PER_INTERVAL, MapInstance, MapInstanceId, Mate, MateContent, MateFight, MateKey,
    MateLimits, MateRevival, Medal, Monster, MonsterCast, MonsterKey, NewGroundItem, NewMate, NewMonster, NewNpc, Npc,
    NpcKey, OpenWindow, Player, PlayerFlags, PlayerKey, PlayerOverrides, PointPool, Progress, ProgressRecord,
    QUICK_BARS, QUICK_SLOTS, QuickEntry, Respawn, Rng, Role, SavedBuff, Social, Standing, TRACE_HITS, TeamDelay,
    TimerKey, TradeItem, TradeSide, Transformation, Walk, WindowKind, World, landing_cell, nearest_walkable_cell,
    random_open_cell, random_walkable_cell,
};

/// The shard's social side tables (D157): invitations, groups and the players' social caches, as the social systems
/// name them (`world::social`).
pub use world::social;

/// Paths on a map's grid (`docs/spec/monsters/ai.md` §5): what [`Ctx::search_path`] answers and the route a walker
/// keeps.
pub use world::path;

/// The items of the world (`docs/spec/items/instances.md`): instances, the inventory and its moves, item events, as
/// the inventory system and the stats system name them.
pub use world::items;

use proto::{DecodeError, DecodeErrorKind, Packet, Reader};

/// Reads a whole channel line (header first) as packet `P`, as the channel reads it: `^` separates fields like a
/// space (`proto::Reader::channel_line`).
///
/// # Errors
/// [`DecodeError`] when the header is not `P`'s or a field does not read.
pub fn decode<'a, P: Packet<'a>>(line: &'a str) -> Result<P, DecodeError> {
    let mut reader = Reader::channel_line(line);
    if reader.token()? != P::HEADER {
        return Err(DecodeError::new(DecodeErrorKind::WrongHeader));
    }
    P::decode_body(&mut reader)
}

/// Writes `packet` (header and fields) as text into `out`, after what it holds: a packet another packet embeds (an
/// item's `e_info` in a NosBazaar listing, D167).
pub fn encode_into<'a, P: Packet<'a>>(packet: &P, out: &mut String) {
    proto::encode_into(packet, out);
}

/// The header of a channel line: its first field, or a leading glued chat/command prefix (`/`, `;`, `:`, `!`, `%`)
/// when the client glues the body straight after it (D159).
#[must_use]
pub fn header_of(line: &str) -> &str {
    let first = Reader::channel_line(line).next_token().unwrap_or("");
    if matches!(first.as_bytes().first(), Some(b'/' | b';' | b':' | b'!' | b'%')) {
        &first[..1]
    } else {
        first
    }
}

/// The body of a channel line whose header is the single-byte glued prefix `prefix` (one of `/`, `;`, `:`, `!`, `%`).
/// Strips the prefix byte and a single optional space/caret separator immediately after it.
#[must_use]
pub fn glued_body(line: &str, prefix: u8) -> Option<&str> {
    let trimmed = line.trim_start_matches([' ', '^']);
    let rest = trimmed
        .as_bytes()
        .first()
        .filter(|&&b| b == prefix)
        .map(|_| &trimmed[1..])?;
    Some(rest.strip_prefix(' ').unwrap_or(rest))
}
