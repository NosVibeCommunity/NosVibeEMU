//! [`World`]: the state one shard owns — its players, its map instances and their output — and the operations that
//! keep them in step. Data and operations only: what happens when is the shard's (`shard`), what it means the systems'.

use crate::attackers::Attacker;
use crate::companions::Companion;
use crate::effects::Effects;
use crate::entity::{ClientId, Entity, EntityKind, EntityKinds, GroundKey, Local, MateKey, MonsterKey, NpcKey};
use crate::gm::{GmOverride, GmOverrideKind, GmOverrides};
use crate::ground::{GroundItem, NewGroundItem};
use crate::instance::{MapInstance, MapInstanceId};
use crate::interaction::HeldAnswer;
use crate::items::{ItemBlock, ItemIds, ItemsSnapshot, NoItemId, WallTime};
use crate::mates::{Mate, NewMate};
use crate::monsters::{Monster, NewMonster};
use crate::npcs::{NewNpc, Npc};
use crate::output::{Audience, CODEPAGES, Flushed, OUTPUT_LIMIT, OUTPUT_SHRINKS_PER_FLUSH, Output, codepage_index};
use crate::path::{PathFinder, PathStats, Reach, Search};
use crate::player::{Location, Player, PlayerKey, SaveState, SessionId};
use crate::population::{PopulationLayout, Respawn};
use crate::progress::ProgressRecord;
use crate::sheets::MonsterSheets;
use crate::slab::{Slab, SlabKey, SlabLayoutError};
use crate::social::{SocialCache, SocialTables};
use crate::time::GameTime;
use content::{CellPos, Content, Grid};
use core::fmt;
use ids::{ChannelId, CharacterId, ItemInstanceId, ItemVnum, MapId, SpawnId};
use proto::channel::encode_server_packet;
use smallvec::SmallVec;
use std::collections::BTreeMap;

/// Why a world operation was refused. Each is a bug in the caller (the shard checks before), reported instead of
/// panicking so that a fault stays in its map (`docs/spec/world/runtime.md`, "Faults").
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WorldError {
    /// Another player already has this session.
    DuplicateSession(SessionId),
    /// This character is already in the world.
    DuplicateCharacter(CharacterId),
    /// No such player (it left, or the key is stale).
    NoPlayer(PlayerKey),
    /// No such map instance (it was dropped, or the key is stale).
    NoInstance(MapInstanceId),
    /// The player already stands on a map.
    AlreadyPlaced(PlayerKey),
    /// The player stands on no map.
    NotPlaced(PlayerKey),
    /// No such monster, NPC, ground item or mate (it is gone, or the key is stale).
    NoEntity(Entity),
    /// The player has no such companion, or it stands on a map already.
    NoCompanion(PlayerKey),
    /// The instance gave its last client ID: it takes no further monster, NPC or ground item.
    ClientIdsExhausted(MapInstanceId),
}

impl fmt::Display for WorldError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::DuplicateSession(session) => write!(f, "{session} already has a player"),
            Self::DuplicateCharacter(character) => write!(f, "character {character} is already in the world"),
            Self::NoPlayer(player) => write!(f, "no {player}"),
            Self::NoInstance(instance) => write!(f, "no {instance}"),
            Self::AlreadyPlaced(player) => write!(f, "{player} already stands on a map"),
            Self::NotPlaced(player) => write!(f, "{player} stands on no map"),
            Self::NoEntity(entity) => write!(f, "no {entity}"),
            Self::NoCompanion(player) => write!(f, "{player} has no such companion off its map"),
            Self::ClientIdsExhausted(instance) => write!(f, "{instance} has no client ID left"),
        }
    }
}

impl std::error::Error for WorldError {}

/// A player left a map instance ([`World::detach`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Left {
    /// Where it stood.
    pub location: Location,
    /// When the instance went warm because it was the last player: the instance's warm epoch, for its wind-down
    /// timer ([`World::wind_down`]).
    pub went_warm: Option<u32>,
}

/// A player arrived on a map instance ([`World::attach`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Joined {
    /// Whether the instance was warm (it had no player): its wind-down is cancelled.
    pub woke: bool,
}

#[derive(Debug)]
struct Entry {
    player: Player,
    output: Output,
    /// The output stage in which its buffer was last recorded ([`OutputStage::epoch`]).
    staged_in: u64,
}

/// A held answer before a stage first wrote to it: its length and the save it waited for.
type HeldBefore = (usize, Option<u64>);

/// Output written since [`World::stage_output`], so that a handler that fails takes its packets with it.
#[derive(Debug, Default)]
struct OutputStage {
    /// Whether a stage is open.
    open: bool,
    /// Counts the stages: an entry recorded in an earlier one is recorded again.
    epoch: u64,
    /// The length of the pending list when the stage opened.
    pending: usize,
    /// Each buffer written in the stage, with its length and overflow flag before the first write.
    touched: Vec<(PlayerKey, usize, bool)>,
    /// Each held answer written in the stage ([`World::hold`]), with what it was before the first write: its length
    /// and version, or `None` when there was none.
    held: Vec<(PlayerKey, Option<HeldBefore>)>,
    /// The length of the list of answers waiting for their save when the stage opened.
    holding: usize,
    /// The length of the list of routed players when the stage opened.
    routed: usize,
}

/// Where packets go besides a session's buffer: the stage that can take them back, the sessions to flush, the answers
/// waiting for their save and the players whose output is routed into their held answer (until the end of the
/// message: [`World::hold`]).
#[derive(Debug, Default)]
struct Sinks {
    stage: OutputStage,
    pending: Vec<PlayerKey>,
    holding: Vec<PlayerKey>,
    routed: Vec<PlayerKey>,
}

/// The players, map instances and output of one shard.
///
/// Every collection has a fixed order (slabs in slot order, `BTreeMap`s, instance player lists in arrival order), so
/// the same operations give the same state and the same bytes on every run. Warm, the operations of a step allocate
/// nothing: buffers and scratch space keep their capacity.
#[derive(Debug, Default)]
pub struct World {
    players: Slab<Entry>,
    by_session: BTreeMap<SessionId, PlayerKey>,
    by_character: BTreeMap<CharacterId, PlayerKey>,
    instances: Slab<MapInstance>,
    /// The base instance of each map of each channel: the one players walk into (instances of other kinds come with
    /// their phases).
    base: BTreeMap<(ChannelId, MapId), MapInstanceId>,
    /// The links the clients still draw while a commit's link reconcile waits ([`World::hold_links`]): each map whose
    /// link the commit changed, with the map it was linked to before; by map. Empty otherwise.
    held_links: Vec<(MapId, Option<MapId>)>,
    /// The active instances (players on them), in key order: what ticks, without a scan of the warm ones.
    active: Vec<MapInstanceId>,
    /// The output's sinks: `pending`, the sessions whose output became non-empty since the last flush, in that order;
    /// `holding`, the players whose held answer waits for the engine's save (D141), in the order first held (the
    /// engine sends each a save at the end of the step, [`World::take_holding`]); `routed`, the players whose output
    /// goes into their held answer until the end of the message; `stage`, the output written by the handler running
    /// now, to undo if it fails.
    sinks: Sinks,
    /// Sessions whose buffer a burst grew beyond [`OUTPUT_KEEP`]: it shrinks back at the first flush that finds it
    /// empty, so a session that goes quiet after a burst does not keep the capacity ([`Output::listed`]).
    oversized: Vec<PlayerKey>,
    /// Scratch: recipients of a broadcast.
    recipients: Vec<PlayerKey>,
    /// Scratch: a packet's text in a codepage.
    encoded: Vec<u8>,
    /// Scratch: the packed packet.
    packed: Vec<u8>,
    /// Scratch: a non-ASCII broadcast packed once per codepage ([`CODEPAGES`] order), so the recipients can be served
    /// in the audience's order.
    packed_by_codepage: [Vec<u8>; CODEPAGES.len()],
    /// The item numbers the shard may give new items.
    item_ids: ItemIds,
    /// The items no new instance may be made of now: a content change that removes them is being committed (D67, PR
    /// #12 P3), with the generation of the reload that set it (Q1).
    item_block: ItemBlock,
    /// The day number the host last sent (`DayChanged`): the day the specialist points refill on (D109); 0 until the
    /// host sent one.
    day: u32,
    /// The wall-clock time of game time zero, in microseconds since the Unix epoch (the shard's configuration).
    wall_start: i64,
    /// The monster sheets of the content version, one per kind in use (D88).
    monster_sheets: MonsterSheets,
    /// Respawns listed again because they could not come back ([`World::retry_respawn`]).
    respawn_retries: u64,
    /// Packets written and packed so far: one per [`World::send`], one per codepage of a [`World::broadcast`] (what
    /// tells a packet encoded once for its audience from one encoded per recipient).
    packed_packets: u64,
    /// The instances whose first spawn refused for want of a client ID, until the shard reports them
    /// ([`World::take_exhausted_instances`]).
    exhausted: Vec<MapInstanceId>,
    /// The shard's path searches and their scratch (D86).
    paths: PathFinder,
    /// The social side tables: invitations, groups, each player's social cache (D157).
    social: SocialTables,
    /// The game master overrides (D175): speed, size, zoom, god mode, of the players that have one.
    gm: GmOverrides,
}

impl World {
    /// An empty world.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    // Players.

    /// Adds a player, on no map yet.
    ///
    /// # Errors
    /// [`WorldError::DuplicateSession`] or [`WorldError::DuplicateCharacter`]; [`WorldError::AlreadyPlaced`] never
    /// (a new [`Player`] stands nowhere).
    pub fn insert_player(&mut self, player: Player) -> Result<PlayerKey, WorldError> {
        if self.by_session.contains_key(&player.session) {
            return Err(WorldError::DuplicateSession(player.session));
        }
        if self.by_character.contains_key(&player.character) {
            return Err(WorldError::DuplicateCharacter(player.character));
        }
        let (session, character) = (player.session, player.character);
        let key = PlayerKey(self.players.insert(Entry {
            player: Player {
                location: None,
                ..player
            },
            output: Output::default(),
            staged_in: 0,
        }));
        self.by_session.insert(session, key);
        self.by_character.insert(character, key);
        Ok(key)
    }

    /// Removes a player, taking it off its map first; its unsent output is dropped (the session is gone).
    ///
    /// # Errors
    /// [`WorldError::NoPlayer`].
    pub fn remove_player(&mut self, key: PlayerKey, now: GameTime) -> Result<(Player, Option<Left>), WorldError> {
        let left = match self.detach(key, now) {
            Ok(left) => Some(left),
            Err(WorldError::NotPlaced(_)) => None,
            Err(error) => return Err(error),
        };
        self.remove_mates_of(key);
        let entry = self.players.remove(key.0).ok_or(WorldError::NoPlayer(key))?;
        self.by_session.remove(&entry.player.session);
        self.by_character.remove(&entry.player.character);
        self.social.drop_player(key, entry.player.character);
        self.gm.drop_player(key);
        Ok((entry.player, left))
    }

    /// A player.
    #[must_use]
    pub fn player(&self, key: PlayerKey) -> Option<&Player> {
        self.players.get(key.0).map(|entry| &entry.player)
    }

    /// A player, to change its systems' state (its public fields; see [`Player`]).
    #[must_use]
    pub fn player_mut(&mut self, key: PlayerKey) -> Option<&mut Player> {
        self.players.get_mut(key.0).map(|entry| &mut entry.player)
    }

    /// A player's save state, to change: the engine's (its save and exit sequences), never a system's.
    #[must_use]
    pub fn save_state_mut(&mut self, key: PlayerKey) -> Option<&mut SaveState> {
        self.players.get_mut(key.0).map(|entry| &mut entry.player.save)
    }

    /// The social side tables (D157): pending invitations, groups and the players' social caches.
    #[must_use]
    pub const fn social(&self) -> &SocialTables {
        &self.social
    }

    /// The social side tables, to change (the social systems'; a player's entries go when it leaves the world).
    pub const fn social_mut(&mut self) -> &mut SocialTables {
        &mut self.social
    }

    /// What one player's social state costs, in bytes (`social_bytes_per_player`, D157): its part of the ledger
    /// ([`crate::progress::Social`], in the box the player row points to) and what the social side tables hold of it.
    #[must_use]
    pub fn social_bytes(&self, key: PlayerKey) -> Option<usize> {
        self.player(key)
            .map(|player| size_of::<crate::progress::Social>() + self.social.player_bytes(key, player.character))
    }

    /// The game master overrides (D175, [`crate::gm`]): what a game master's command set on the players, transient.
    #[must_use]
    pub const fn gm_overrides(&self) -> &GmOverrides {
        &self.gm
    }

    /// Sets a game master override on a player in the world (D175); the previous override of its kind, if any. Kept
    /// across map changes; gone when the player leaves the world.
    ///
    /// # Errors
    /// [`WorldError::NoPlayer`].
    pub fn set_gm_override(&mut self, key: PlayerKey, value: GmOverride) -> Result<Option<GmOverride>, WorldError> {
        if self.player(key).is_none() {
            return Err(WorldError::NoPlayer(key));
        }
        Ok(self.gm.set(key, value))
    }

    /// Clears a player's game master override of `kind`; what it was, if set.
    pub fn clear_gm_override(&mut self, key: PlayerKey, kind: GmOverrideKind) -> Option<GmOverride> {
        self.gm.clear(key, kind)
    }

    /// What one player's game master overrides cost, in bytes (`gm_override_bytes`, D175): its entry in the side
    /// table, 0 without one (every player but a game master's test subject).
    #[must_use]
    pub fn gm_override_bytes(&self, key: PlayerKey) -> Option<usize> {
        self.player(key).map(|_| self.gm.player_bytes(key))
    }

    /// The current day number (`docs/spec/specialists/points.md` §3); 0 until the host sent one.
    #[must_use]
    pub const fn day(&self) -> u32 {
        self.day
    }

    /// The wall-clock time of game time `at` (microseconds since the Unix epoch): the shard's start as the host gave
    /// it plus `at`. The only way the world compares a stored wall-clock time (a mute's end), and as deterministic as
    /// its game time (`AGENTS.md` §1.6: the anchor is configuration, recorded with the shard).
    #[must_use]
    pub const fn wall_time(&self, at: GameTime) -> WallTime {
        let millis = if at.as_millis() > i64::MAX as u64 {
            i64::MAX
        } else {
            at.as_millis() as i64
        };
        WallTime(self.wall_start.saturating_add(millis.saturating_mul(1000)))
    }

    /// Sets the wall-clock time of game time zero: the engine's, from its configuration.
    pub const fn set_wall_start(&mut self, micros: i64) {
        self.wall_start = micros;
    }

    /// Sets the current day: the engine's, on the host's `DayChanged`.
    pub const fn set_day(&mut self, day: u32) {
        self.day = day;
    }

    // Item numbers.

    /// The item numbers the shard holds.
    #[must_use]
    pub const fn item_ids(&self) -> &ItemIds {
        &self.item_ids
    }

    /// The item numbers, to grant a block or ask for one: the engine's, never a system's.
    pub const fn item_ids_mut(&mut self) -> &mut ItemIds {
        &mut self.item_ids
    }

    /// For the engine's save: a player's inventory as the snapshot of save `version` writes it, its change mark
    /// cleared and the events it carries first keyed for that version (`docs/spec/world/saves.md` §4).
    pub fn take_items_snapshot(&mut self, key: PlayerKey, version: u64) -> Option<ItemsSnapshot> {
        let items = &mut self.players.get_mut(key.0)?.player.items;
        items.take_snapshot(version);
        Some(items.snapshot())
    }

    /// For the engine's save: a player's progress as the snapshot of save `version` taken at `now` writes it, its
    /// change mark cleared and the gold events it carries first keyed for that version.
    pub fn take_progress_snapshot(&mut self, key: PlayerKey, version: u64, now: GameTime) -> Option<ProgressRecord> {
        let player = &mut self.players.get_mut(key.0)?.player;
        player.progress_changed = false;
        player.progress.key_gold_events(version);
        let mut record = player.progress.record(now);
        record.companions = player.companions.as_ref().map(|c| c.records()).unwrap_or_default();
        Some(record)
    }

    /// For the engine's save: the newest snapshot of a player sent is stored, so are the item and gold events it
    /// carried.
    pub fn events_stored(&mut self, key: PlayerKey) {
        if let Some(entry) = self.players.get_mut(key.0) {
            entry.player.items.events_stored();
            entry.player.progress.gold_events_stored();
        }
    }

    // Held answers (D141, `docs/spec/economy/durability.md`).

    /// Writes a packet, given as text, into a player's held answer instead of its output: written in its codepage and
    /// packed as [`World::send`] does, released to its output once the save that holds the outcome is stored
    /// ([`World::release_held`]). Staged as output is: a handler that fails holds nothing. A held answer whose save
    /// was sent already waits for a new one (what is written now may change what it shows).
    ///
    /// From then until the end of the message ([`World::take_holding`]), every packet sent to the player goes into
    /// its held answer too: what the held action caused (its events' packets: stats, skills, looks) reaches the
    /// client with the answer, never before the save is stored (council P7B U2). Others get their copies at once.
    pub fn hold(&mut self, key: PlayerKey, text: &str) {
        let Some(entry) = self.players.get_mut(key.0) else {
            return;
        };
        self.encoded.clear();
        entry.player.codepage.encode_into(text, &mut self.encoded);
        self.packed.clear();
        encode_server_packet(&self.encoded, &mut self.packed);
        self.packed_packets += 1;
        hold_packed(entry, key, &self.packed, &mut self.sinks);
    }

    /// For the engine, at the end of a step: the players whose held answer waits for its save, in the order first
    /// held, moved into `into` (cleared first). A player that left or whose answer is gone is still listed: the engine
    /// checks each.
    ///
    /// It ends the message: what is sent to a player from now on goes to its output again.
    pub fn take_holding(&mut self, into: &mut Vec<PlayerKey>) {
        self.end_routing();
        into.clear();
        into.append(&mut self.sinks.holding);
    }

    /// For the engine: the save of version `version` holds a player's held answer (sent now). The first such save is
    /// kept: every snapshot from it on holds the outcome, so any of them stored releases the answer. A retry (a later,
    /// higher version) never moves it up, or a save already sent between the two (a periodic one, a map change's) that
    /// is stored would be ignored (council P7A N3).
    pub fn held_saved_as(&mut self, key: PlayerKey, version: u64) {
        if let Some(held) = self.held_mut(key) {
            held.version.get_or_insert(version);
        }
    }

    /// For the engine: a save of a player's held answer failed; whether it is the first failure (the player is told
    /// once).
    pub fn held_delayed(&mut self, key: PlayerKey) -> bool {
        self.held_mut(key)
            .is_some_and(|held| !core::mem::replace(&mut held.delayed, true))
    }

    /// For the engine: the save of `version` is stored. A held answer whose save is `version` or older goes to the
    /// player's output now; whether one did.
    pub fn release_held(&mut self, key: PlayerKey, version: u64) -> bool {
        let Some(entry) = self.players.get_mut(key.0) else {
            return false;
        };
        let due = entry
            .player
            .interaction
            .as_ref()
            .and_then(|i| i.held.as_ref())
            .is_some_and(|held| held.version.is_some_and(|saved| saved <= version));
        if !due {
            return false;
        }
        let Some(held) = entry.player.interaction.as_mut().and_then(|i| i.held.take()) else {
            return false;
        };
        entry.player.drop_empty_interaction();
        append_output(entry, key, &held.bytes, &mut self.sinks.stage, &mut self.sinks.pending);
        true
    }

    /// Puts back a player's held answer and its place in the list of answers waiting for their save (a recording's
    /// snapshot).
    pub fn restore_held(&mut self, key: PlayerKey, held: HeldAnswer) {
        let Some(entry) = self.players.get_mut(key.0) else {
            return;
        };
        if held.version.is_none() {
            self.sinks.holding.push(key);
        }
        entry.player.interaction.get_or_insert_with(Box::default).held = Some(held);
    }

    fn held_mut(&mut self, key: PlayerKey) -> Option<&mut HeldAnswer> {
        self.players.get_mut(key.0)?.player.interaction.as_mut()?.held.as_mut()
    }

    /// The number of a new item of `vnum`: none while its definition is being removed ([`NoItemId::Removing`]), nor
    /// when the shard has none left ([`NoItemId::Exhausted`]: none until the host's first block arrives, nor when
    /// items are made faster than blocks come). The rule creating the item refuses then. Every new item takes its
    /// number here, so no rule makes one around the block.
    ///
    /// # Errors
    /// [`NoItemId`].
    pub fn new_item_id(&mut self, vnum: ItemVnum) -> Result<ItemInstanceId, NoItemId> {
        if self.item_block.blocks(vnum) {
            return Err(NoItemId::Removing);
        }
        self.item_ids.take().ok_or(NoItemId::Exhausted)
    }

    /// The items no new instance may be made of now, with the latest reload generation seen.
    #[must_use]
    pub const fn item_block(&self) -> &ItemBlock {
        &self.item_block
    }

    /// The block, for the engine (the host's block and lift messages, a commit, a snapshot's restore), never a
    /// system's.
    pub const fn item_block_mut(&mut self) -> &mut ItemBlock {
        &mut self.item_block
    }

    /// The player entered a map at `now` (the engine's map join); `false` when it is gone.
    pub fn entered_map(&mut self, key: PlayerKey, now: GameTime) -> bool {
        self.players
            .get_mut(key.0)
            .map(|entry| entry.player.map_changed_at = now)
            .is_some()
    }

    /// The player of a session.
    #[must_use]
    pub fn player_by_session(&self, session: SessionId) -> Option<PlayerKey> {
        self.by_session.get(&session).copied()
    }

    /// The player of a character.
    #[must_use]
    pub fn player_by_character(&self, character: CharacterId) -> Option<PlayerKey> {
        self.by_character.get(&character).copied()
    }

    /// Every player, in table order.
    pub fn players(&self) -> impl Iterator<Item = (PlayerKey, &Player)> {
        self.players.iter().map(|(key, entry)| (PlayerKey(key), &entry.player))
    }

    /// How many players.
    #[must_use]
    pub const fn player_count(&self) -> usize {
        self.players.len()
    }

    // Table layout (a recording's snapshot and its restore).

    /// The players table's free slots, in free-list order ([`Slab::free_slots`]).
    #[must_use]
    pub fn free_player_slots(&self) -> Vec<SlabKey> {
        self.players.free_slots()
    }

    /// The instances table's free slots, in free-list order ([`Slab::free_slots`]).
    #[must_use]
    pub fn free_instance_slots(&self) -> Vec<SlabKey> {
        self.instances.free_slots()
    }

    /// Lays out an empty world's tables as another world's were ([`Slab::prepare_layout`]): the next players
    /// inserted take the keys `players` in order, the next instances opened the keys `instances`, and the slots
    /// freed in between are reused in the order they were. A restored shard then gives the keys, the replies that
    /// name them and the table order of the shard it was recorded from.
    ///
    /// # Errors
    /// [`SlabLayoutError`] when the world is not empty or a layout contradicts itself.
    pub fn prepare_layout(
        &mut self,
        players: &[SlabKey],
        free_players: &[SlabKey],
        instances: &[SlabKey],
        free_instances: &[SlabKey],
    ) -> Result<(), SlabLayoutError> {
        self.players.prepare_layout(players, free_players)?;
        self.instances.prepare_layout(instances, free_instances)
    }

    // Map instances.

    /// A map instance.
    #[must_use]
    pub fn instance(&self, id: MapInstanceId) -> Option<&MapInstance> {
        self.instances.get(id.0)
    }

    /// Every map instance, in table order.
    pub fn instances(&self) -> impl Iterator<Item = (MapInstanceId, &MapInstance)> {
        self.instances
            .iter()
            .map(|(key, instance)| (MapInstanceId(key), instance))
    }

    /// How many map instances (active and warm).
    #[must_use]
    pub const fn instance_count(&self) -> usize {
        self.instances.len()
    }

    /// The base instance of a map on a channel, if it runs.
    #[must_use]
    pub fn base_instance(&self, channel: ChannelId, map: MapId) -> Option<MapInstanceId> {
        self.base.get(&(channel, map)).copied()
    }

    /// The instance whose players hear `instance`'s, and the other way round: when `instance` is the base instance of
    /// a map that `content` links to another (`MapDef::linked`), that map's base instance on the same channel, if it is
    /// open. Other instances (a staging instance, later raids and time-spaces) have none. The link is read from the
    /// content at each call (one look-up in the maps table), but while a commit's link reconcile waits a map whose
    /// link it changed keeps the link of the version before ([`World::hold_links`]): what the clients draw. The
    /// engine's read (its broadcasts); a system resolves a link through its view (`Ctx::linked_instance`).
    ///
    /// Source: owner, 2026-12-04 (the game's behaviour; `docs/spec/world/visibility.md` §1).
    #[must_use]
    pub fn linked_instance(&self, content: &Content, instance: MapInstanceId) -> Option<MapInstanceId> {
        self.linked_instance_by(instance, |map| content.map(map)?.linked())
    }

    /// [`World::linked_instance`] with the link of a map given by `linked` (a reader's view), unless it is held.
    pub fn linked_instance_by(
        &self,
        instance: MapInstanceId,
        linked: impl FnOnce(MapId) -> Option<MapId>,
    ) -> Option<MapInstanceId> {
        if self.base.len() < 2 {
            return None;
        }
        let found = self.instances.get(instance.0)?;
        if !found.is_base() {
            return None;
        }
        let (channel, map) = (found.channel(), found.map());
        let linked = if self.held_links.is_empty() {
            linked(map)
        } else {
            match self.held_links.binary_search_by_key(&map, |&(held, _)| held) {
                Ok(index) => self.held_links.get(index).and_then(|&(_, before)| before),
                Err(_) => linked(map),
            }
        }?;
        self.base.get(&(channel, linked)).copied()
    }

    /// Holds the links of the version before a commit for the maps whose link it changed (each with the map it was
    /// linked to, or none), until [`World::release_links`]: until the engine's link reconcile runs, every broadcast
    /// and every join reads the links the clients still draw, so nobody is told of a player across a link it does not
    /// draw, nor misses a departure across one it draws (`docs/spec/content/reload.md` §5).
    pub fn hold_links(&mut self, mut links: Vec<(MapId, Option<MapId>)>) {
        links.sort_unstable_by_key(|&(map, _)| map);
        links.dedup_by_key(|&mut (map, _)| map);
        self.held_links = links;
    }

    /// Lets the held links go ([`World::hold_links`]): the content's links count from now on. The links that were
    /// held, by map.
    pub fn release_links(&mut self) -> Vec<(MapId, Option<MapId>)> {
        core::mem::take(&mut self.held_links)
    }

    /// The links held ([`World::hold_links`]), by map.
    #[must_use]
    pub fn held_links(&self) -> &[(MapId, Option<MapId>)] {
        &self.held_links
    }

    /// The active map instances (players on them), in a fixed order (by key).
    #[must_use]
    pub fn active_instances(&self) -> &[MapInstanceId] {
        &self.active
    }

    /// A new map instance of a map on a channel that is not its base instance (warm, without players): players are
    /// put on it by the engine only, like the staging instance of fault recovery. It winds down like any other.
    pub fn open_instance(&mut self, channel: ChannelId, map: MapId, now: GameTime) -> MapInstanceId {
        MapInstanceId(self.instances.insert(MapInstance::new(map, channel, now)))
    }

    /// The base instance of a map on a channel, created (warm, without players) if the map was cold. The second value
    /// says whether it was created. The caller checks that the map exists in the content.
    pub fn open_base_instance(&mut self, channel: ChannelId, map: MapId, now: GameTime) -> (MapInstanceId, bool) {
        if let Some(&id) = self.base.get(&(channel, map)) {
            return (id, false);
        }
        let id = MapInstanceId(self.instances.insert(MapInstance::new_base(map, channel, now)));
        self.base.insert((channel, map), id);
        (id, true)
    }

    /// Puts a player that stands nowhere on `cell` of a map instance. The caller checks the cell against the grid.
    ///
    /// # Errors
    /// [`WorldError::NoPlayer`], [`WorldError::NoInstance`], [`WorldError::AlreadyPlaced`].
    pub fn attach(&mut self, key: PlayerKey, instance: MapInstanceId, cell: CellPos) -> Result<Joined, WorldError> {
        let entry = self.players.get_mut(key.0).ok_or(WorldError::NoPlayer(key))?;
        if entry.player.location.is_some() {
            return Err(WorldError::AlreadyPlaced(key));
        }
        let map_instance = self
            .instances
            .get_mut(instance.0)
            .ok_or(WorldError::NoInstance(instance))?;
        let location = Location {
            instance,
            map: map_instance.map(),
            cell,
        };
        let woke = map_instance.add(key);
        map_instance.population.spatial.insert(Local::Player(key.0), cell);
        set_location(&mut entry.player, Some(location));
        if woke && let Err(at) = self.active.binary_search(&instance) {
            self.active.insert(at, instance);
        }
        Ok(Joined { woke })
    }

    /// Takes a player off its map instance. When it was the last one, the instance goes warm: schedule its wind-down
    /// with the epoch in [`Left::went_warm`].
    ///
    /// # Errors
    /// [`WorldError::NoPlayer`], [`WorldError::NotPlaced`].
    pub fn detach(&mut self, key: PlayerKey, now: GameTime) -> Result<Left, WorldError> {
        let entry = self.players.get_mut(key.0).ok_or(WorldError::NoPlayer(key))?;
        let location = entry.player.location.ok_or(WorldError::NotPlaced(key))?;
        set_location(&mut entry.player, None);
        let went_warm = self.instances.get_mut(location.instance.0).and_then(|instance| {
            instance.population.spatial.remove(Local::Player(key.0), location.cell);
            instance.remove(key, now).then_some(instance.warm_epoch())
        });
        if went_warm.is_some() {
            self.deactivate(location.instance);
        }
        Ok(Left { location, went_warm })
    }

    /// Moves a player to another cell of its map instance. The caller checks the cell against the grid.
    ///
    /// # Errors
    /// [`WorldError::NoPlayer`], [`WorldError::NotPlaced`].
    pub fn move_player(&mut self, key: PlayerKey, cell: CellPos) -> Result<(), WorldError> {
        let entry = self.players.get_mut(key.0).ok_or(WorldError::NoPlayer(key))?;
        let location = entry.player.location.ok_or(WorldError::NotPlaced(key))?;
        set_location(&mut entry.player, Some(Location { cell, ..location }));
        if let Some(instance) = self.instances.get_mut(location.instance.0) {
            instance
                .population
                .spatial
                .moved(Local::Player(key.0), location.cell, cell);
        }
        Ok(())
    }

    /// Drops a map instance whose wind-down is due, if it is still warm since the time `epoch` names; whether it was
    /// dropped. A player who arrived in the meantime (and maybe left again) made the timer stale.
    pub fn wind_down(&mut self, instance: MapInstanceId, epoch: u32) -> bool {
        let due = self.instances.get(instance.0).is_some_and(|map_instance| {
            map_instance.players().is_empty()
                && !matches!(map_instance.lifecycle(), crate::Lifecycle::Active)
                && map_instance.warm_epoch() == epoch
        });
        if due {
            self.drop_instance(instance);
        }
        due
    }

    /// Drops a map instance at once, whoever is on it (a failed instance), and appends to `evicted` the players that
    /// stood on it, now on no map. Every player is checked, not only the instance's own list, which the failure may
    /// have left half-updated. Whether the instance existed.
    pub fn evict_instance(&mut self, instance: MapInstanceId, evicted: &mut Vec<PlayerKey>) -> bool {
        for (key, entry) in self.players.iter_mut() {
            if entry.player.instance() == Some(instance) {
                set_location(&mut entry.player, None);
                evicted.push(PlayerKey(key));
            }
        }
        self.drop_instance(instance)
    }

    fn drop_instance(&mut self, instance: MapInstanceId) -> bool {
        let Some(dropped) = self.instances.remove(instance.0) else {
            return false;
        };
        self.deactivate(instance);
        let base = (dropped.channel(), dropped.map());
        if self.base.get(&base) == Some(&instance) {
            self.base.remove(&base);
        }
        true
    }

    fn deactivate(&mut self, instance: MapInstanceId) {
        if let Ok(at) = self.active.binary_search(&instance) {
            self.active.remove(at);
        }
    }

    // Monsters, NPCs and ground items (`docs/spec/monsters/entities.md`). Their cells change only here, so the spatial
    // index stays right; the rest of a row is the systems' to change through `*_mut`.

    /// Puts a monster on a map instance at `now` with the instance's next client ID. The caller checks the cell
    /// against the grid.
    ///
    /// # Errors
    /// [`WorldError::NoInstance`]; [`WorldError::ClientIdsExhausted`] when the instance has no client ID left.
    pub fn spawn_monster(
        &mut self,
        instance: MapInstanceId,
        new: NewMonster,
        now: GameTime,
    ) -> Result<MonsterKey, WorldError> {
        let map = self
            .instances
            .get_mut(instance.0)
            .ok_or(WorldError::NoInstance(instance))?;
        let Some(slot) = map.population.add_monster(new, now) else {
            if map.population.first_refusal() {
                self.exhausted.push(instance);
            }
            return Err(WorldError::ClientIdsExhausted(instance));
        };
        Ok(MonsterKey { instance, slot })
    }

    /// Puts a monster back as a recording holds it (its client ID, cell and state): for a restore after
    /// [`World::prepare_population`], never in play.
    ///
    /// # Errors
    /// [`WorldError::NoInstance`].
    pub fn restore_monster(&mut self, instance: MapInstanceId, monster: Monster) -> Result<MonsterKey, WorldError> {
        let map = self
            .instances
            .get_mut(instance.0)
            .ok_or(WorldError::NoInstance(instance))?;
        let slot = map.population.insert_monster(monster);
        Ok(MonsterKey { instance, slot })
    }

    /// A monster's attackers, in the order first seen (`docs/spec/monsters/ai.md` §3): whom the AI may follow, and
    /// what combat reads for experience and drop ownership (task 5.6). None for a monster that is gone.
    #[must_use]
    pub fn attackers(&self, key: MonsterKey) -> &[Attacker] {
        self.instances
            .get(key.instance.0)
            .map_or(&[], |map| map.population.attackers(key.slot))
    }

    /// Notes an attacker of a monster at `at` ([`crate::Attackers::note`]: refreshed when listed, else added, the one seen
    /// longest ago dropped when the list is full).
    ///
    /// # Errors
    /// [`WorldError::NoEntity`] when the monster is gone.
    pub fn note_attacker(&mut self, key: MonsterKey, entity: Entity, at: GameTime) -> Result<(), WorldError> {
        let noted = self
            .instances
            .get_mut(key.instance.0)
            .is_some_and(|map| map.population.note_attacker(key.slot, entity, at));
        noted.then_some(()).ok_or(WorldError::NoEntity(Entity::Monster(key)))
    }

    /// Notes an attacker of a monster at `at` that dealt it `damage` ([`crate::Attackers::note_damage`]).
    ///
    /// # Errors
    /// [`WorldError::NoEntity`] when the monster is gone.
    pub fn note_damage(
        &mut self,
        key: MonsterKey,
        entity: Entity,
        at: GameTime,
        damage: u64,
    ) -> Result<(), WorldError> {
        let noted = self
            .instances
            .get_mut(key.instance.0)
            .is_some_and(|map| map.population.note_damage(key.slot, entity, at, damage));
        noted.then_some(()).ok_or(WorldError::NoEntity(Entity::Monster(key)))
    }

    /// Keeps the attackers of a monster that `keep` accepts.
    pub fn retain_attackers(&mut self, key: MonsterKey, keep: impl FnMut(&Attacker) -> bool) {
        if let Some(map) = self.instances.get_mut(key.instance.0) {
            map.population.retain_attackers(key.slot, keep);
        }
    }

    /// Forgets every attacker of a monster.
    pub fn forget_attackers(&mut self, key: MonsterKey) {
        if let Some(map) = self.instances.get_mut(key.instance.0) {
            map.population.forget_attackers(key.slot);
        }
    }

    /// An entity's running buffs (`docs/spec/combat/buffs.md`): a player's on its row, a monster's in its instance's
    /// pool. `None` when it has none or is gone.
    #[must_use]
    pub fn effects(&self, entity: Entity) -> Option<&Effects> {
        match entity {
            Entity::Player(key) => self.player(key)?.effects.as_deref(),
            Entity::Monster(key) => self.instances.get(key.instance.0)?.population.effects(key.slot),
            Entity::Mate(key) => self.mate(key)?.effects.as_deref(),
            Entity::Npc(_) | Entity::Ground(_) => None,
        }
    }

    /// An entity's running buffs to change, made empty when it has none; `None` for one that is gone or runs no buffs
    /// (an NPC, a ground item).
    pub fn effects_mut(&mut self, entity: Entity) -> Option<&mut Effects> {
        match entity {
            Entity::Player(key) => Some(&mut **self.player_mut(key)?.effects.get_or_insert_with(Box::default)),
            Entity::Monster(key) => self.instances.get_mut(key.instance.0)?.population.effects_mut(key.slot),
            Entity::Mate(key) => Some(&mut **self.mate_mut(key)?.effects.get_or_insert_with(Box::default)),
            Entity::Npc(_) | Entity::Ground(_) => None,
        }
    }

    /// Takes an entity's running buffs away; what it had.
    pub fn take_effects(&mut self, entity: Entity) -> Option<Box<Effects>> {
        match entity {
            Entity::Player(key) => self.player_mut(key)?.effects.take(),
            Entity::Monster(key) => self
                .instances
                .get_mut(key.instance.0)?
                .population
                .take_effects(key.slot),
            Entity::Mate(key) => self.mate_mut(key)?.effects.take(),
            Entity::Npc(_) | Entity::Ground(_) => None,
        }
    }

    /// The monsters of an instance with running buffs, by slot (a recording writes them down).
    pub fn buffed_monsters(&self, instance: MapInstanceId) -> impl Iterator<Item = (MonsterKey, &Effects)> {
        self.instances
            .get(instance.0)
            .map(|map| map.population.buffed())
            .unwrap_or_default()
            .iter()
            .map(move |(slot, effects)| (MonsterKey { instance, slot: *slot }, &**effects))
    }

    /// The mates of an instance with running buffs, in table order (the buffs system's tick visits them): no list kept,
    /// the instance's mates are few (at most two per player).
    pub fn buffed_mates(&self, instance: MapInstanceId) -> impl Iterator<Item = (MateKey, &Effects)> {
        self.mates(instance)
            .filter_map(|(key, mate)| mate.effects.as_deref().filter(|e| !e.is_empty()).map(|e| (key, e)))
    }

    /// Takes a monster off its instance.
    pub fn remove_monster(&mut self, key: MonsterKey) -> Option<Monster> {
        self.instances
            .get_mut(key.instance.0)?
            .population
            .remove_monster(key.slot)
    }

    /// A monster.
    #[must_use]
    pub fn monster(&self, key: MonsterKey) -> Option<&Monster> {
        self.instances.get(key.instance.0)?.population.monsters.get(key.slot)
    }

    /// A monster, to change (its cell through [`World::move_monster`]).
    #[must_use]
    pub fn monster_mut(&mut self, key: MonsterKey) -> Option<&mut Monster> {
        self.instances
            .get_mut(key.instance.0)?
            .population
            .monsters
            .get_mut(key.slot)
    }

    /// Moves a monster to another cell of its instance. The caller checks the cell against the grid.
    ///
    /// # Errors
    /// [`WorldError::NoEntity`].
    pub fn move_monster(&mut self, key: MonsterKey, cell: CellPos) -> Result<(), WorldError> {
        let moved = self
            .instances
            .get_mut(key.instance.0)
            .is_some_and(|map| map.population.move_monster(key.slot, cell));
        moved.then_some(()).ok_or(WorldError::NoEntity(Entity::Monster(key)))
    }

    /// The monsters of an instance, in table order (none for an instance that is gone).
    pub fn monsters(&self, instance: MapInstanceId) -> impl Iterator<Item = (MonsterKey, &Monster)> {
        self.instances.get(instance.0).into_iter().flat_map(move |map| {
            map.population
                .monsters
                .iter()
                .map(move |(slot, monster)| (MonsterKey { instance, slot }, monster))
        })
    }

    /// The first monster of an instance after `after` in table order (the first when `None`): a walk of the table that
    /// lets the caller act between two steps ([`Slab::next_after`]).
    #[must_use]
    pub fn next_monster(&self, instance: MapInstanceId, after: Option<MonsterKey>) -> Option<(MonsterKey, &Monster)> {
        let map = self.instances.get(instance.0)?;
        let (slot, monster) = map.population.monsters.next_after(after.map(|key| key.slot))?;
        Some((MonsterKey { instance, slot }, monster))
    }

    /// The monsters table's free slots of an instance, in free-list order (a recording's snapshot).
    #[must_use]
    pub fn free_monster_slots(&self, instance: MapInstanceId) -> Vec<SlabKey> {
        self.instances
            .get(instance.0)
            .map_or_else(Vec::new, |map| map.population.monsters.free_slots())
    }

    /// Puts an NPC on a map instance with the instance's next client ID. The caller checks the cell.
    ///
    /// # Errors
    /// [`WorldError::NoInstance`]; [`WorldError::ClientIdsExhausted`].
    pub fn spawn_npc(&mut self, instance: MapInstanceId, new: NewNpc) -> Result<NpcKey, WorldError> {
        let map = self
            .instances
            .get_mut(instance.0)
            .ok_or(WorldError::NoInstance(instance))?;
        let Some(slot) = map.population.add_npc(new) else {
            if map.population.first_refusal() {
                self.exhausted.push(instance);
            }
            return Err(WorldError::ClientIdsExhausted(instance));
        };
        Ok(NpcKey { instance, slot })
    }

    /// Puts an NPC back as a recording holds it ([`World::restore_monster`]).
    ///
    /// # Errors
    /// [`WorldError::NoInstance`].
    pub fn restore_npc(&mut self, instance: MapInstanceId, npc: Npc) -> Result<NpcKey, WorldError> {
        let map = self
            .instances
            .get_mut(instance.0)
            .ok_or(WorldError::NoInstance(instance))?;
        let slot = map.population.insert_npc(npc);
        Ok(NpcKey { instance, slot })
    }

    /// Takes an NPC off its instance.
    pub fn remove_npc(&mut self, key: NpcKey) -> Option<Npc> {
        self.instances.get_mut(key.instance.0)?.population.remove_npc(key.slot)
    }

    /// An NPC.
    #[must_use]
    pub fn npc(&self, key: NpcKey) -> Option<&Npc> {
        self.instances.get(key.instance.0)?.population.npcs.get(key.slot)
    }

    /// An NPC, to change (its cell through [`World::move_npc`]).
    #[must_use]
    pub fn npc_mut(&mut self, key: NpcKey) -> Option<&mut Npc> {
        self.instances
            .get_mut(key.instance.0)?
            .population
            .npcs
            .get_mut(key.slot)
    }

    /// Moves an NPC to another cell of its instance. The caller checks the cell.
    ///
    /// # Errors
    /// [`WorldError::NoEntity`].
    pub fn move_npc(&mut self, key: NpcKey, cell: CellPos) -> Result<(), WorldError> {
        let moved = self
            .instances
            .get_mut(key.instance.0)
            .is_some_and(|map| map.population.move_npc(key.slot, cell));
        moved.then_some(()).ok_or(WorldError::NoEntity(Entity::Npc(key)))
    }

    /// The NPCs of an instance, in table order.
    pub fn npcs(&self, instance: MapInstanceId) -> impl Iterator<Item = (NpcKey, &Npc)> {
        self.instances.get(instance.0).into_iter().flat_map(move |map| {
            map.population
                .npcs
                .iter()
                .map(move |(slot, npc)| (NpcKey { instance, slot }, npc))
        })
    }

    /// The first NPC of an instance after `after` in table order ([`World::next_monster`]).
    #[must_use]
    pub fn next_npc(&self, instance: MapInstanceId, after: Option<NpcKey>) -> Option<(NpcKey, &Npc)> {
        let map = self.instances.get(instance.0)?;
        let (slot, npc) = map.population.npcs.next_after(after.map(|key| key.slot))?;
        Some((NpcKey { instance, slot }, npc))
    }

    /// The NPCs table's free slots of an instance, in free-list order.
    #[must_use]
    pub fn free_npc_slots(&self, instance: MapInstanceId) -> Vec<SlabKey> {
        self.instances
            .get(instance.0)
            .map_or_else(Vec::new, |map| map.population.npcs.free_slots())
    }

    /// Puts an item on the ground of a map instance at `now`, with the instance's next client ID (task 5.8 drops).
    ///
    /// # Errors
    /// [`WorldError::NoInstance`]; [`WorldError::ClientIdsExhausted`].
    pub fn drop_ground_item(
        &mut self,
        instance: MapInstanceId,
        new: NewGroundItem,
        now: GameTime,
    ) -> Result<GroundKey, WorldError> {
        let map = self
            .instances
            .get_mut(instance.0)
            .ok_or(WorldError::NoInstance(instance))?;
        let Some(slot) = map.population.add_ground(new, now) else {
            if map.population.first_refusal() {
                self.exhausted.push(instance);
            }
            return Err(WorldError::ClientIdsExhausted(instance));
        };
        Ok(GroundKey { instance, slot })
    }

    /// Puts a ground item back as a recording holds it ([`World::restore_monster`]).
    ///
    /// # Errors
    /// [`WorldError::NoInstance`].
    pub fn restore_ground_item(&mut self, instance: MapInstanceId, item: GroundItem) -> Result<GroundKey, WorldError> {
        let map = self
            .instances
            .get_mut(instance.0)
            .ok_or(WorldError::NoInstance(instance))?;
        let slot = map.population.insert_ground(item);
        Ok(GroundKey { instance, slot })
    }

    /// Takes an item off the ground.
    pub fn remove_ground_item(&mut self, key: GroundKey) -> Option<GroundItem> {
        self.instances
            .get_mut(key.instance.0)?
            .population
            .remove_ground(key.slot)
    }

    /// An item on the ground.
    #[must_use]
    pub fn ground_item(&self, key: GroundKey) -> Option<&GroundItem> {
        self.instances.get(key.instance.0)?.population.ground.get(key.slot)
    }

    /// An item on the ground, to change.
    #[must_use]
    pub fn ground_item_mut(&mut self, key: GroundKey) -> Option<&mut GroundItem> {
        self.instances
            .get_mut(key.instance.0)?
            .population
            .ground
            .get_mut(key.slot)
    }

    /// The items on the ground of an instance, in table order.
    pub fn ground_items(&self, instance: MapInstanceId) -> impl Iterator<Item = (GroundKey, &GroundItem)> {
        self.instances.get(instance.0).into_iter().flat_map(move |map| {
            map.population
                .ground
                .iter()
                .map(move |(slot, item)| (GroundKey { instance, slot }, item))
        })
    }

    /// The first ground item of an instance after `after` in table order ([`World::next_monster`]).
    #[must_use]
    pub fn next_ground_item(
        &self,
        instance: MapInstanceId,
        after: Option<GroundKey>,
    ) -> Option<(GroundKey, &GroundItem)> {
        let map = self.instances.get(instance.0)?;
        let (slot, item) = map.population.ground.next_after(after.map(|key| key.slot))?;
        Some((GroundKey { instance, slot }, item))
    }

    /// The ground table's free slots of an instance, in free-list order.
    #[must_use]
    pub fn free_ground_slots(&self, instance: MapInstanceId) -> Vec<SlabKey> {
        self.instances
            .get(instance.0)
            .map_or_else(Vec::new, |map| map.population.ground.free_slots())
    }

    // Mates (`docs/spec/companions/entities.md` §2). A mate's cell changes only here; its record's link to it too.

    /// Puts a team member of `new.owner` on the owner's map instance with the instance's next client ID, and links its
    /// record to it. The caller checks the cell against the grid.
    ///
    /// # Errors
    /// [`WorldError::NoPlayer`]; [`WorldError::NotPlaced`] when the owner stands on no map;
    /// [`WorldError::NoEntity`] when it has no such companion or it stands on a map already;
    /// [`WorldError::ClientIdsExhausted`].
    pub fn spawn_mate(&mut self, new: NewMate) -> Result<MateKey, WorldError> {
        let player = self.player(new.owner).ok_or(WorldError::NoPlayer(new.owner))?;
        let instance = player.instance().ok_or(WorldError::NotPlaced(new.owner))?;
        let companion = player.companions().and_then(|c| c.get(new.companion));
        if companion.is_none_or(|c| c.mate().is_some_and(|mate| self.mate(mate).is_some())) {
            return Err(WorldError::NoCompanion(new.owner));
        }
        let map = self
            .instances
            .get_mut(instance.0)
            .ok_or(WorldError::NoInstance(instance))?;
        let Some(slot) = map.population.add_mate(new) else {
            if map.population.first_refusal() {
                self.exhausted.push(instance);
            }
            return Err(WorldError::ClientIdsExhausted(instance));
        };
        let key = MateKey { instance, slot };
        if let Some(companions) = self
            .players
            .get_mut(new.owner.0)
            .and_then(|e| e.player.companions.as_mut())
        {
            companions.set_mate(new.companion, Some(key));
        }
        Ok(key)
    }

    /// Puts a mate back as a recording holds it (its client ID, cell and state), and links its owner's record to it:
    /// for a restore after [`World::prepare_population`], never in play.
    ///
    /// # Errors
    /// [`WorldError::NoInstance`].
    pub fn restore_mate(&mut self, instance: MapInstanceId, mate: Mate) -> Result<MateKey, WorldError> {
        let (owner, companion) = (mate.owner(), mate.companion());
        let map = self
            .instances
            .get_mut(instance.0)
            .ok_or(WorldError::NoInstance(instance))?;
        let slot = map.population.insert_mate(mate);
        let key = MateKey { instance, slot };
        if let Some(companions) = self.players.get_mut(owner.0).and_then(|e| e.player.companions.as_mut()) {
            companions.set_mate(companion, Some(key));
        }
        Ok(key)
    }

    /// Takes a mate off its instance and unlinks its owner's record.
    pub fn remove_mate(&mut self, key: MateKey) -> Option<Mate> {
        let mate = self
            .instances
            .get_mut(key.instance.0)?
            .population
            .remove_mate(key.slot)?;
        if let Some(companions) = self
            .players
            .get_mut(mate.owner().0)
            .and_then(|e| e.player.companions.as_mut())
            .filter(|c| c.get(mate.companion()).is_some_and(|r| r.mate() == Some(key)))
        {
            companions.set_mate(mate.companion(), None);
        }
        Some(mate)
    }

    /// Takes every mate of `owner` off its instance (none sent: what the caller tells the clients is its own).
    fn remove_mates_of(&mut self, owner: PlayerKey) {
        let keys = self
            .player(owner)
            .and_then(Player::companions)
            .map(|c| {
                c.team_members()
                    .filter_map(Companion::mate)
                    .collect::<SmallVec<[MateKey; 2]>>()
            })
            .unwrap_or_default();
        for key in keys {
            self.remove_mate(key);
        }
    }

    /// A mate.
    #[must_use]
    pub fn mate(&self, key: MateKey) -> Option<&Mate> {
        self.instances.get(key.instance.0)?.population.mates.get(key.slot)
    }

    /// A mate, to change (its cell through [`World::move_mate`]).
    #[must_use]
    pub fn mate_mut(&mut self, key: MateKey) -> Option<&mut Mate> {
        self.instances
            .get_mut(key.instance.0)?
            .population
            .mates
            .get_mut(key.slot)
    }

    /// A mate and its record on its owner.
    #[must_use]
    pub fn mate_record(&self, key: MateKey) -> Option<(&Mate, &Companion)> {
        let mate = self.mate(key)?;
        let record = self.player(mate.owner())?.companions()?.get(mate.companion())?;
        (record.mate() == Some(key)).then_some((mate, record))
    }

    /// Rebuilds a mate's stat sheet (task 6.5, D119): its monster `def` at its record's level with `rules`' tables, a
    /// partner's worn items and card (when transformed), its running buffs; `content` reads the items. The sheet is
    /// boxed on its first build and keeps its buffers after. Whether the mate (and its record) exists.
    pub fn rebuild_mate_sheet(
        &mut self,
        key: MateKey,
        def: &content::MonsterDef,
        rules: &content::Companions,
        content: &dyn rules::stats::StatsContent,
    ) -> bool {
        let Some(mate) = self
            .instances
            .get_mut(key.instance.0)
            .and_then(|map| map.population.mates.get_mut(key.slot))
        else {
            return false;
        };
        let Some(owner) = self.players.get(mate.owner().0).map(|entry| &entry.player) else {
            return false;
        };
        let Some(record) = owner
            .companions()
            .and_then(|c| c.get(mate.companion()))
            .filter(|record| record.mate() == Some(key))
        else {
            return false;
        };
        let partner = record.is_partner();
        let holder = rules::stats::CompanionHolder {
            vnum: record.vnum,
            def,
            rules,
            partner,
            level: record.level,
            transformed: record.live.transformed,
            family: self.social.cache(mate.owner()).map_or(0, SocialCache::family_percent),
        };
        let gear = crate::items::MateGear {
            partner: partner.then(|| (owner.items(), record.at().slot)),
            buffs: mate.effects.as_deref(),
        };
        let sheet = mate.sheet.get_or_insert_with(Box::default);
        sheet.rebuild_companion(&holder, &gear, content);
        true
    }

    /// A mate's stat sheet, once built ([`World::rebuild_mate_sheet`]): what combat reads of a mate.
    #[must_use]
    pub fn mate_sheet(&self, key: MateKey) -> Option<&rules::stats::StatSheet> {
        self.mate(key)?.sheet.as_deref()
    }

    /// Moves a mate to another cell of its instance. The caller checks the cell against the grid.
    ///
    /// # Errors
    /// [`WorldError::NoEntity`].
    pub fn move_mate(&mut self, key: MateKey, cell: CellPos) -> Result<(), WorldError> {
        let moved = self
            .instances
            .get_mut(key.instance.0)
            .is_some_and(|map| map.population.move_mate(key.slot, cell));
        moved.then_some(()).ok_or(WorldError::NoEntity(Entity::Mate(key)))
    }

    /// The mates of an instance, in table order.
    pub fn mates(&self, instance: MapInstanceId) -> impl Iterator<Item = (MateKey, &Mate)> {
        self.instances.get(instance.0).into_iter().flat_map(move |map| {
            map.population
                .mates
                .iter()
                .map(move |(slot, mate)| (MateKey { instance, slot }, mate))
        })
    }

    /// The first mate of an instance after `after` in table order ([`World::next_monster`]).
    #[must_use]
    pub fn next_mate(&self, instance: MapInstanceId, after: Option<MateKey>) -> Option<(MateKey, &Mate)> {
        let map = self.instances.get(instance.0)?;
        let (slot, mate) = map.population.mates.next_after(after.map(|key| key.slot))?;
        Some((MateKey { instance, slot }, mate))
    }

    /// The mates table's free slots of an instance, in free-list order.
    #[must_use]
    pub fn free_mate_slots(&self, instance: MapInstanceId) -> Vec<SlabKey> {
        self.instances
            .get(instance.0)
            .map_or_else(Vec::new, |map| map.population.mates.free_slots())
    }

    /// Lays out an instance's empty entity tables as a recorded instance's were, with its client ID counter
    /// ([`Slab::prepare_layout`]): call it right after the instance is opened, before anything stands on it.
    ///
    /// # Errors
    /// [`SlabLayoutError`] when the instance is gone or not empty, or a layout contradicts itself.
    pub fn prepare_population(
        &mut self,
        instance: MapInstanceId,
        layout: &PopulationLayout<'_>,
    ) -> Result<(), SlabLayoutError> {
        self.instances
            .get_mut(instance.0)
            .ok_or(SlabLayoutError::Slots)?
            .population
            .prepare_layout(layout)
    }

    /// The monster, NPC or ground item of an instance the client knows by `id` as a `kind` ([`EntityKind::Player`]
    /// never matches: a player is known by its character).
    #[must_use]
    pub fn entity_by_client_id(&self, instance: MapInstanceId, kind: EntityKind, id: ClientId) -> Option<Entity> {
        let map = self.instances.get(instance.0)?;
        Some(map.population.by_client_id(kind, id)?.on(instance))
    }

    /// Every entity of a kind of `kinds` on `instance` whose cell lies within `radius` cells of `cell` on both axes
    /// (the square of side `2 × radius + 1`), appended to `out` bucket by bucket (rows, then columns, each bucket in
    /// entity order: a fixed order). An invisible game master is listed too: the caller filters. Allocates nothing once
    /// `out` has room (D84).
    pub fn within(
        &self,
        instance: MapInstanceId,
        cell: CellPos,
        radius: u16,
        kinds: EntityKinds,
        out: &mut Vec<Entity>,
    ) {
        self.for_each_within(instance, cell, radius, kinds, |entity, _| out.push(entity));
    }

    /// [`World::within`] without a buffer: `found` gets each entity with its cell, in the same order. Allocates
    /// nothing.
    pub fn for_each_within(
        &self,
        instance: MapInstanceId,
        cell: CellPos,
        radius: u16,
        kinds: EntityKinds,
        mut found: impl FnMut(Entity, CellPos),
    ) {
        let Some(map) = self.instances.get(instance.0) else {
            return;
        };
        let near = |at: CellPos| at.x.abs_diff(cell.x) <= radius && at.y.abs_diff(cell.y) <= radius;
        let population = &map.population;
        population.spatial.candidates(cell, radius, kinds, |local| {
            let at = match local {
                Local::Player(slot) => self
                    .players
                    .get(slot)
                    .and_then(|entry| entry.player.location)
                    .map(|at| at.cell),
                Local::Monster(slot) => population.monsters.get(slot).map(Monster::cell),
                Local::Npc(slot) => population.npcs.get(slot).map(Npc::cell),
                Local::Ground(slot) => population.ground.get(slot).map(GroundItem::cell),
                Local::Mate(slot) => population.mates.get(slot).map(Mate::cell),
            };
            if let Some(at) = at.filter(|&at| near(at)) {
                found(local.on(instance), at);
            }
        });
    }

    /// A path from `from` to `to` on `grid` (the grid of the map the caller walks on), within the shard's searches of
    /// the tick at `now` ([`crate::path::PathFinder::search`], D86).
    pub fn search_path(&mut self, grid: &Grid, now: GameTime, from: CellPos, to: CellPos) -> Search {
        self.paths.search(grid, now, from, to)
    }

    /// Whether a walker can go from `from` to `to` on `grid` within `max_cost` (the walk check's wall test,
    /// [`crate::path::PathFinder::walkable_within`]), with the shard's path scratch, outside the tick's searches.
    pub fn walkable_within(&mut self, grid: &Grid, from: CellPos, to: CellPos, max_cost: u32) -> Reach {
        self.paths.walkable_within(grid, from, to, max_cost)
    }

    /// What the shard's path searches did so far.
    #[must_use]
    pub const fn path_stats(&self) -> PathStats {
        self.paths.stats()
    }

    /// Lists a placement's respawn, due at `due` (the map tick takes it, D82).
    ///
    /// # Errors
    /// [`WorldError::NoInstance`].
    pub fn schedule_respawn(
        &mut self,
        instance: MapInstanceId,
        due: GameTime,
        spawn: SpawnId,
    ) -> Result<(), WorldError> {
        let map = self
            .instances
            .get_mut(instance.0)
            .ok_or(WorldError::NoInstance(instance))?;
        map.population.schedule_respawn(Respawn { due, spawn });
        Ok(())
    }

    /// Lists again a respawn that could not come back (its placement has no walkable cell, or its definition no sheet),
    /// due at `due`, and counts it ([`World::respawn_retries`]).
    ///
    /// # Errors
    /// [`WorldError::NoInstance`].
    pub fn retry_respawn(&mut self, instance: MapInstanceId, due: GameTime, spawn: SpawnId) -> Result<(), WorldError> {
        self.schedule_respawn(instance, due, spawn)?;
        self.respawn_retries += 1;
        Ok(())
    }

    /// How many respawns were listed again because they could not come back ([`World::retry_respawn`]).
    #[must_use]
    pub const fn respawn_retries(&self) -> u64 {
        self.respawn_retries
    }

    /// The earliest respawn of an instance due at `now`, taken off its list.
    pub fn take_due_respawn(&mut self, instance: MapInstanceId, now: GameTime) -> Option<Respawn> {
        self.instances.get_mut(instance.0)?.population.due_respawn(now)
    }

    /// Takes every respawn of `spawn` off an instance's list (its placement was removed); how many.
    pub fn cancel_respawn(&mut self, instance: MapInstanceId, spawn: SpawnId) -> usize {
        self.instances
            .get_mut(instance.0)
            .map_or(0, |map| map.population.cancel_respawn(spawn))
    }

    /// The monster sheets of the content version (D88).
    #[must_use]
    pub const fn monster_sheets(&self) -> &MonsterSheets {
        &self.monster_sheets
    }

    /// The monster sheets, to add one built on the version.
    pub const fn monster_sheets_mut(&mut self) -> &mut MonsterSheets {
        &mut self.monster_sheets
    }

    /// The instances that refused a spawn for want of a client ID since the last call, each once in its life: the
    /// shard reports them for the host to log.
    pub fn take_exhausted_instances(&mut self) -> std::vec::Drain<'_, MapInstanceId> {
        self.exhausted.drain(..)
    }

    /// What one monster costs: its row in its instance's table (it owns nothing on the heap; its kind's sheet is
    /// shared).
    #[must_use]
    pub const fn monster_bytes() -> usize {
        size_of::<Monster>()
    }

    // Output.

    /// Packets written and packed so far (see the field): a measure of the output's work, for tests.
    #[must_use]
    pub const fn packets_packed(&self) -> u64 {
        self.packed_packets
    }

    /// Sends a packet, given as text, to one player: written in its codepage and packed.
    pub fn send(&mut self, key: PlayerKey, text: &str) {
        let Some(entry) = self.players.get_mut(key.0) else {
            return;
        };
        self.encoded.clear();
        entry.player.codepage.encode_into(text, &mut self.encoded);
        self.packed.clear();
        encode_server_packet(&self.encoded, &mut self.packed);
        self.packed_packets += 1;
        append(entry, key, &self.packed, &mut self.sinks);
    }

    /// Sends a packet, given as text, to a player's output at once, never behind its held answer: what the engine says
    /// about the wait itself (the save is delayed).
    pub fn send_now(&mut self, key: PlayerKey, text: &str) {
        let Some(entry) = self.players.get_mut(key.0) else {
            return;
        };
        self.encoded.clear();
        entry.player.codepage.encode_into(text, &mut self.encoded);
        self.packed.clear();
        encode_server_packet(&self.encoded, &mut self.packed);
        self.packed_packets += 1;
        append_output(entry, key, &self.packed, &mut self.sinks.stage, &mut self.sinks.pending);
    }

    /// Sends a packet, given as text, to an audience: the text is written and packed once per codepage present in the
    /// audience (once in all when it is ASCII), and the bytes appended to each recipient's buffer. `content` says
    /// which maps are linked ([`World::linked_instance`]).
    pub fn broadcast(&mut self, content: &Content, audience: Audience, text: &str) {
        if text.is_ascii() {
            match audience {
                Audience::Player(key) => {
                    let Some(entry) = self.players.get_mut(key.0) else {
                        return;
                    };
                    self.packed.clear();
                    encode_server_packet(text.as_bytes(), &mut self.packed);
                    self.packed_packets += 1;
                    append(entry, key, &self.packed, &mut self.sinks);
                    return;
                }
                Audience::Map(instance)
                | Audience::MapExcept(instance, _)
                | Audience::Instance(instance)
                | Audience::InstanceExcept(instance, _) => {
                    let (except, linked) = match audience {
                        Audience::Map(_) => (None, self.linked_instance(content, instance)),
                        Audience::MapExcept(_, except) => (Some(except), self.linked_instance(content, instance)),
                        Audience::Instance(_) => (None, None),
                        Audience::InstanceExcept(_, except) => (Some(except), None),
                        _ => unreachable!(),
                    };
                    let Self {
                        instances,
                        players,
                        packed,
                        packed_packets,
                        sinks,
                        ..
                    } = self;
                    let primary = instances.get(instance.0).map(MapInstance::players).unwrap_or(&[]);
                    let secondary = linked
                        .and_then(|id| instances.get(id.0))
                        .map(MapInstance::players)
                        .unwrap_or(&[]);
                    let has_recipient = |slice: &[PlayerKey]| match except {
                        None => !slice.is_empty(),
                        Some(ex) => slice.len() > 1 || (slice.len() == 1 && slice[0] != ex),
                    };
                    if !has_recipient(primary) && !has_recipient(secondary) {
                        return;
                    }
                    packed.clear();
                    encode_server_packet(text.as_bytes(), packed);
                    *packed_packets += 1;
                    for slice in [primary, secondary] {
                        for &key in slice {
                            if Some(key) == except {
                                continue;
                            }
                            if let Some(entry) = players.get_mut(key.0) {
                                append(entry, key, packed, sinks);
                            }
                        }
                    }
                    return;
                }
                Audience::Shard | Audience::ShardExcept(_) => {}
            }
        }
        self.recipients.clear();
        let (instance, except, linked) = match audience {
            Audience::Player(key) => {
                self.recipients.push(key);
                (None, None, None)
            }
            Audience::Map(instance) => (Some(instance), None, self.linked_instance(content, instance)),
            Audience::MapExcept(instance, except) => {
                (Some(instance), Some(except), self.linked_instance(content, instance))
            }
            Audience::Instance(instance) => (Some(instance), None, None),
            Audience::InstanceExcept(instance, except) => (Some(instance), Some(except), None),
            Audience::Shard => {
                self.recipients
                    .extend(self.players.iter().map(|(key, _)| PlayerKey(key)));
                (None, None, None)
            }
            Audience::ShardExcept(except) => {
                self.recipients.extend(
                    self.players
                        .iter()
                        .map(|(key, _)| PlayerKey(key))
                        .filter(|&key| key != except),
                );
                (None, None, None)
            }
        };
        for heard in [instance, linked].into_iter().flatten() {
            if let Some(map_instance) = self.instances.get(heard.0) {
                let players = map_instance.players().iter();
                self.recipients.extend(players.filter(|&&key| Some(key) != except));
            }
        }
        if self.recipients.is_empty() {
            return;
        }
        if text.is_ascii() {
            // The same bytes in every codepage.
            self.packed.clear();
            encode_server_packet(text.as_bytes(), &mut self.packed);
            self.packed_packets += 1;
            for &key in &self.recipients {
                if let Some(entry) = self.players.get_mut(key.0) {
                    append(entry, key, &self.packed, &mut self.sinks);
                }
            }
            return;
        }
        // Written and packed once per codepage present, then delivered in the audience's order (the flush order
        // follows who got output first).
        let mut present = [false; CODEPAGES.len()];
        for key in &self.recipients {
            if let Some(entry) = self.players.get(key.0) {
                present[codepage_index(entry.player.codepage)] = true;
            }
        }
        for ((codepage, packed), _) in CODEPAGES
            .iter()
            .zip(self.packed_by_codepage.iter_mut())
            .zip(present)
            .filter(|(_, present)| *present)
        {
            self.encoded.clear();
            codepage.encode_into(text, &mut self.encoded);
            packed.clear();
            encode_server_packet(&self.encoded, packed);
            self.packed_packets += 1;
        }
        for &key in &self.recipients {
            let Some(entry) = self.players.get_mut(key.0) else {
                continue;
            };
            let Some(packed) = self.packed_by_codepage.get(codepage_index(entry.player.codepage)) else {
                continue;
            };
            append(entry, key, packed, &mut self.sinks);
        }
    }

    /// Opens an output stage: what is sent until [`World::commit_output`] or [`World::rollback_output`] can be
    /// taken back. The engine opens one around each call of system code, so that a handler that panics sends
    /// nothing (`docs/spec/world/runtime.md`, "Faults"). Warm, it allocates nothing.
    pub fn stage_output(&mut self) {
        let sinks = &mut self.sinks;
        sinks.stage.open = true;
        sinks.stage.epoch += 1;
        sinks.stage.pending = sinks.pending.len();
        sinks.stage.touched.clear();
        sinks.stage.held.clear();
        sinks.stage.holding = sinks.holding.len();
        sinks.stage.routed = sinks.routed.len();
    }

    /// Keeps what was sent since [`World::stage_output`].
    pub fn commit_output(&mut self) {
        self.sinks.stage.open = false;
        self.sinks.stage.touched.clear();
        self.sinks.stage.held.clear();
    }

    /// Takes back what was sent since [`World::stage_output`]: each buffer written goes back to its length before.
    pub fn rollback_output(&mut self) {
        let Sinks {
            stage,
            pending,
            holding,
            routed,
        } = &mut self.sinks;
        for (key, len, overflowed) in stage.touched.drain(..) {
            if let Some(entry) = self.players.get_mut(key.0) {
                entry.output.bytes.truncate(len);
                entry.output.overflowed = overflowed;
            }
        }
        pending.truncate(stage.pending);
        for (key, before) in stage.held.drain(..) {
            let Some(entry) = self.players.get_mut(key.0) else {
                continue;
            };
            let Some(interaction) = entry.player.interaction.as_mut() else {
                continue;
            };
            match before {
                Some((len, version)) => {
                    if let Some(held) = interaction.held.as_mut() {
                        held.bytes.truncate(len);
                        held.version = version;
                    }
                }
                None => interaction.held = None,
            }
            entry.player.drop_empty_interaction();
        }
        holding.truncate(stage.holding);
        routed.truncate(stage.routed);
        stage.open = false;
    }

    /// Ends the routing of every player's output into its held answer ([`World::hold`]): the message that held it is
    /// over.
    fn end_routing(&mut self) {
        self.sinks.routed.clear();
    }

    /// Hands every session's output of the step to `flush`, in the order the sessions first got output, and empties
    /// the buffers (they keep their capacity).
    pub fn flush(&mut self, flush: &mut dyn FnMut(Flushed<'_>)) {
        // A message always ends its routing first (the engine's save of held answers); a flush never leaves it on.
        self.end_routing();
        // A grown buffer that got nothing in this step shrinks back; one still in use keeps its capacity. A key whose
        // player left (or whose slot a new player took) just leaves the list. Idle and quiet buffers share one budget
        // of shrinks per flush; those past it stay listed for the next flushes.
        let mut shrink_budget = OUTPUT_SHRINKS_PER_FLUSH;
        let players = &mut self.players;
        self.oversized.retain(|key| {
            let Some(entry) = players.get_mut(key.0) else {
                return false;
            };
            if !entry.output.listed {
                return false;
            }
            if entry.output.is_idle() && shrink_budget > 0 {
                shrink_budget -= 1;
                entry.output.shrink();
                return false;
            }
            true
        });
        for key in self.sinks.pending.drain(..) {
            let Some(entry) = self.players.get_mut(key.0) else {
                continue; // It left in the same step.
            };
            flush(Flushed {
                session: entry.player.session,
                codepage: entry.player.codepage,
                bytes: &entry.output.bytes,
                overflowed: entry.output.overflowed,
            });
            if entry.output.clear(&mut shrink_budget) {
                self.oversized.push(key);
            }
        }
    }

    /// Whether some output waits for [`World::flush`].
    #[must_use]
    pub fn has_output(&self) -> bool {
        !self.sinks.pending.is_empty()
    }

    // Memory (plan §11).

    /// The bytes this world holds on the heap: its tables, every player's name and output buffer, every map
    /// instance's spilled list, its indexes (estimated: a `BTreeMap` entry is counted as twice its key and value) and
    /// its scratch space. Grids are not counted: they belong to the content version and are shared.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        let players: usize = self
            .players
            .iter()
            .map(|(_, entry)| entry.player.heap_bytes() + entry.output.bytes.capacity())
            .sum();
        let instances: usize = self.instances.iter().map(|(_, instance)| instance.heap_bytes()).sum();
        let indexes = 2
            * (self.by_session.len() * size_of::<(SessionId, PlayerKey)>()
                + self.by_character.len() * size_of::<(CharacterId, PlayerKey)>()
                + self.base.len() * size_of::<((ChannelId, MapId), MapInstanceId)>())
            + self.active.capacity() * size_of::<MapInstanceId>()
            + self.held_links.capacity() * size_of::<(MapId, Option<MapId>)>();
        let scratch = (self.sinks.pending.capacity() + self.oversized.capacity() + self.recipients.capacity())
            * size_of::<PlayerKey>()
            + self.sinks.stage.touched.capacity() * size_of::<(PlayerKey, usize, bool)>()
            + self.encoded.capacity()
            + self.packed.capacity()
            + self.packed_by_codepage.iter().map(Vec::capacity).sum::<usize>();
        self.players.heap_bytes()
            + self.social.heap_bytes()
            + self.gm.heap_bytes()
            + players
            + self.instances.heap_bytes()
            + instances
            + indexes
            + scratch
            + self.monster_sheets.heap_bytes()
            + self.paths.heap_bytes()
    }

    /// What one player costs: its row and what it holds on the heap, not counting its output buffer (a session's) nor its
    /// stat sheet (measured on its own: `Player::sheet_bytes`).
    #[must_use]
    pub fn player_bytes(&self, key: PlayerKey) -> Option<usize> {
        self.player(key)
            .map(|player| size_of::<Entry>() - size_of::<Output>() + player.heap_bytes() - player.sheet_bytes())
    }

    /// What one map instance costs: its row and what it holds on the heap (its map's grid is shared content).
    #[must_use]
    pub fn instance_bytes(&self, id: MapInstanceId) -> Option<usize> {
        self.instance(id)
            .map(|instance| size_of::<MapInstance>() + instance.heap_bytes())
    }
}

/// Appends packed bytes for a player: into its held answer while its output is routed there ([`World::hold`]), behind
/// it while it waits for its save ([`queue_behind`]), else to its session's buffer.
fn append(entry: &mut Entry, key: PlayerKey, bytes: &[u8], sinks: &mut Sinks) {
    // Few players are routed at once (the one whose message runs): a scan of the list, kept off the player's row.
    if !sinks.routed.is_empty() && sinks.routed.contains(&key) {
        hold_packed(entry, key, bytes, sinks);
    } else if !queue_behind(entry, key, bytes, sinks) {
        append_output(entry, key, bytes, &mut sinks.stage, &mut sinks.pending);
    }
}

/// Queues packed bytes behind a player's held answer, when it has one: once an answer is held, everything later sent
/// to the player reaches it after the answer, in order (PR #19 B4: a turn-back sent while a wings change waits for its
/// save would otherwise be overtaken by the older look). Queued bytes are not part of the outcome: the save the answer
/// waits for stays the same. Bounded as the session's output is: past [`OUTPUT_LIMIT`] queued, the session is cut off
/// as a flood is. Whether the bytes were taken (queued or dropped).
fn queue_behind(entry: &mut Entry, key: PlayerKey, bytes: &[u8], sinks: &mut Sinks) -> bool {
    let Some(held) = entry.player.interaction.as_mut().and_then(|i| i.held.as_mut()) else {
        return false;
    };
    let stage = &mut sinks.stage;
    if held.bytes.len() + bytes.len() > OUTPUT_LIMIT {
        if stage.open && entry.staged_in != stage.epoch {
            entry.staged_in = stage.epoch;
            stage
                .touched
                .push((key, entry.output.bytes.len(), entry.output.overflowed));
        }
        if entry.output.is_idle() {
            sinks.pending.push(key);
        }
        entry.output.overflowed = true;
        return true;
    }
    if stage.open && !stage.held.iter().any(|(touched, _)| *touched == key) {
        stage.held.push((key, Some((held.bytes.len(), held.version))));
    }
    held.bytes.extend_from_slice(bytes);
    true
}

/// Appends packed bytes to a session's buffer, recording the buffer first when a stage is open, and lists the
/// session for the flush when its buffer was empty.
fn append_output(
    entry: &mut Entry,
    key: PlayerKey,
    bytes: &[u8],
    stage: &mut OutputStage,
    pending: &mut Vec<PlayerKey>,
) {
    if stage.open && entry.staged_in != stage.epoch {
        entry.staged_in = stage.epoch;
        stage
            .touched
            .push((key, entry.output.bytes.len(), entry.output.overflowed));
    }
    if entry.output.push(bytes) {
        pending.push(key);
    }
}

/// Appends packed bytes to a player's held answer (recorded first when a stage is open), lists it for a save when its
/// answer has none yet (or its save was sent: what is added may change what it shows), and routes the player's output
/// there until the end of the message.
fn hold_packed(entry: &mut Entry, key: PlayerKey, bytes: &[u8], sinks: &mut Sinks) {
    let interaction = entry.player.interaction.get_or_insert_with(Box::default);
    let before = interaction.held.as_ref().map(|held| (held.bytes.len(), held.version));
    let stage = &mut sinks.stage;
    if stage.open && !stage.held.iter().any(|(touched, _)| *touched == key) {
        stage.held.push((key, before));
    }
    let held = interaction.held.get_or_insert_with(HeldAnswer::default);
    held.bytes.extend_from_slice(bytes);
    if before.is_none_or(|(_, version)| version.is_some()) {
        held.version = None;
        sinks.holding.push(key);
    }
    if !sinks.routed.contains(&key) {
        sinks.routed.push(key);
    }
}

/// The one function through which every position change of a player goes (its callers keep the instance's spatial
/// index in step). A new position is saved data, so it marks the player dirty; taking a player off its map does not.
fn set_location(player: &mut Player, location: Option<Location>) {
    if location.is_some() {
        player.save.dirty = true;
    }
    player.location = location;
}
