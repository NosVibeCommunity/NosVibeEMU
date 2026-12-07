//! The deterministic simulator (plan §10.2.3, `docs/spec/world/runtime.md`, "Simulator"): every shard of the
//! configured channels on one thread, a virtual clock, generators seeded from the test, an in-memory character store
//! whose saves apply when the simulator steps them, and fake sessions that go through the real channel codec.
//!
//! Everything a client sends and receives goes into a [`Transcript`]; [`run_twice`] runs a scenario on two
//! simulators built alike and fails at the first line where their transcripts differ.
//!
//! The realm coordinator (D153) is one more participant of every round: after the shards' round, the requests they
//! sent it (in shard order, then the order sent) and the save worker's answers about its operations are fed to it,
//! and its answers go into the shards' inboxes for the next round. Multi-channel scenarios are as deterministic as
//! single-shard ones.
//!
//! ```
//! use testkit::sim::{SimConfig, Simulator};
//! # let content = std::sync::Arc::new(content::load(std::path::Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../../synthetic-content"))).unwrap());
//! let mut sim = Simulator::with_game(content, SimConfig::default()).unwrap();
//! assert_eq!(sim.now().as_millis(), 0);
//! sim.advance(60_000); // a minute in no time
//! ```

mod client;
mod mail;
mod store;
mod transcript;

pub use store::{SaveRefused, SimStore};
pub use transcript::{Direction, Divergence, Entry, Transcript};

/// Types of the simulator's API from crates a test may not depend on (a system's tests depend on `testkit`, not on
/// `shard` or `world`: `docs/architecture/crate-graph.md`).
pub use proto::Region;
pub use shard::{CharacterRecord, CommandCaller};
pub use world::{Role, SessionId};

use client::FakeSession;
use content::{Content, Diff};
use game_api::{CommandError, Registry, RegistryErrors};
use ids::{AccountId, ChannelId, CharacterId, CharacterSlot};
use proto::FrameError;
use shard::{
    CommandId, Commit, FaultReport, Impact, Inbound, Outbound, PacketBatch, PacketQueues, Shard, ShardConfig,
    Violation, assign_channels,
};
use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::fmt;
use std::net::{Ipv4Addr, SocketAddrV4};
use std::sync::Arc;
use world::GameTime;

/// How a simulator is laid out.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SimConfig {
    /// The channels, dealt round-robin over the shards (D18).
    pub channels: Vec<ChannelId>,
    /// How many shards.
    pub shards: usize,
    /// The world's seed.
    pub seed: u64,
    /// The tick of active map instances, in milliseconds.
    pub tick_ms: u32,
}

/// The day the simulator's shards start on: day 1 (any day above 0, "never refilled", refills a new character once).
pub const FIRST_DAY: u32 = 1;

impl Default for SimConfig {
    /// One channel on one shard, seed 1.
    fn default() -> Self {
        Self {
            channels: vec![ChannelId::new(1)],
            shards: 1,
            seed: 1,
            tick_ms: shard::DEFAULT_TICK_MS,
        }
    }
}

/// Why the simulator refused a call.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SimError {
    /// No client has this session.
    NoSuchClient(SessionId),
    /// The client's connection is closed.
    Closed(SessionId),
    /// No shard owns this channel.
    NoSuchChannel(ChannelId),
    /// The store has no such character.
    NoSuchCharacter(CharacterId),
    /// The codec refused bytes (a bug in the codec or the world's output).
    Codec(FrameError),
    /// The shard did not answer a command.
    NoReply,
    /// A [`Simulator::jump`] left work due at the new time after [`DRAIN_BATCHES`] batches (a timer that keeps
    /// scheduling itself at no delay): the clock moved, but the world did not settle, as a live `time.advance` answers
    /// then (`docs/spec/world/saves.md` §2).
    Unsettled,
}

impl fmt::Display for SimError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchClient(session) => write!(f, "no client has {session}"),
            Self::Closed(session) => write!(f, "the connection of {session} is closed"),
            Self::NoSuchChannel(channel) => write!(f, "no shard owns channel {channel}"),
            Self::NoSuchCharacter(id) => write!(f, "the store has no character {id}"),
            Self::Codec(error) => write!(f, "the codec refused bytes: {error:?}"),
            Self::NoReply => f.write_str("the shard did not answer the command"),
            Self::Unsettled => f.write_str("a shard did not settle after the clock moved: work is still due"),
        }
    }
}

impl std::error::Error for SimError {}

impl From<FrameError> for SimError {
    fn from(error: FrameError) -> Self {
        Self::Codec(error)
    }
}

/// A client entering the world: an account playing a stored character on a channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Login {
    /// The account.
    pub account: AccountId,
    /// What the account may do.
    pub role: Role,
    /// The character, from the store.
    pub character: CharacterId,
    /// The channel.
    pub channel: ChannelId,
    /// The client's region (its codepage).
    pub region: Region,
}

/// Something the shards asked the host to do that is not a client's packet: what tests check besides transcripts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum HostEvent {
    /// A save was applied to the store, or refused by the version rule.
    Saved {
        /// The character.
        character: CharacterId,
        /// The version.
        version: u64,
        /// Whether the store took it.
        applied: bool,
    },
    /// A character left the world.
    Left {
        /// The session.
        session: SessionId,
        /// The character.
        character: CharacterId,
        /// Its final save's version, if any.
        final_save: Option<u64>,
    },
    /// A session was asked to move to another channel.
    ChannelMove {
        /// The session.
        session: SessionId,
        /// The channel.
        channel: ChannelId,
    },
    /// A channel move was granted: the client got `mz` and `it`, and its connection ended.
    Moved {
        /// The session.
        session: SessionId,
        /// The channel it is sent to.
        channel: ChannelId,
    },
    /// A fault was contained.
    Fault(FaultReport),
    /// The realm contained a fault.
    RealmFault(realm::RealmFault),
}

/// The sessions' inbound queues.
#[derive(Debug, Default)]
struct Queues {
    /// Each session's lines, until its shard takes them.
    batches: BTreeMap<SessionId, PacketBatch>,
    /// The `$` lines taken out as the shard took the batches, as the host does (`runtime::command_line`: by its header, from its first word on), for
    /// [`Simulator::take_command_lines`].
    commands: Vec<(SessionId, Box<str>)>,
}

impl PacketQueues for Queues {
    fn take(&mut self, session: SessionId, batch: &mut PacketBatch) {
        let Some(queued) = self.batches.get_mut(&session) else {
            return;
        };
        if !queued.lines().any(|line| runtime::command_line(line).is_some()) {
            core::mem::swap(queued, batch);
            return;
        }
        for line in queued.lines() {
            if let Some(command) = runtime::command_line(line) {
                self.commands.push((session, command.into()));
            } else {
                batch.push(line);
            }
        }
        queued.clear();
    }
}

#[derive(Debug)]
struct SimShard {
    shard: Shard,
    inbox: VecDeque<Inbound>,
}

/// A save the shards asked for, applied at the next round.
#[derive(Debug)]
enum PendingSave {
    /// One character.
    Single(usize, Box<shard::SavePart>),
    /// A joint save of two.
    Joint(usize, Box<[shard::SavePart; 2]>),
    /// A save with realm rows.
    With(usize, Box<shard::SavePart>, realm::RealmOpId, realm::RealmWrite),
}

/// A barrier not stored yet: its parts with their shards, its realm rows, whether it has something new to write.
#[derive(Debug)]
struct SimBarrier {
    parts: Vec<(usize, shard::SavePart)>,
    realm: Option<(realm::RealmOpId, realm::RealmWrite)>,
    fresh: bool,
}

/// The port of channel 1 in the addresses the simulator publishes for `mz` ([`Simulator::channel_address`]); channel
/// `n` listens on this plus `n - 1`. Made up: no simulated channel listens.
pub const CHANNEL_PORT_BASE: u16 = 4001;

/// A session's part the lobby knows, kept for its channel move.
#[derive(Clone, Copy, Debug)]
struct Held {
    character: CharacterId,
    slot: CharacterSlot,
    channel: ChannelId,
}

/// How many rounds one step may take before it stops: rounds go on while shards produce messages for each other
/// (exits after disconnects, save answers), which ends unless a system loops.
const ROUNDS: u32 = 64;

/// The most steps a [`Simulator::jump`] runs while work is still due at its time, as a live shard's drain of a clock
/// change stops after its batches (`runtime`'s host): beyond, the jump is [`SimError::Unsettled`].
pub const DRAIN_BATCHES: usize = 256;

/// Every shard of the configured channels on one thread, on a virtual clock (see the module documentation).
#[derive(Debug)]
pub struct Simulator {
    now: GameTime,
    shards: Vec<SimShard>,
    shard_of: BTreeMap<ChannelId, usize>,
    sessions: BTreeMap<SessionId, (usize, FakeSession)>,
    held: BTreeMap<SessionId, Held>,
    /// Channel moves waiting for a save: the target and the save's version.
    moves: BTreeMap<SessionId, (ChannelId, u64)>,
    /// Channel moves granted: where each session was sent.
    moved: BTreeMap<SessionId, ChannelId>,
    /// The granted moves whose ticket a client used ([`Simulator::claim_move`]): the lobby takes it once.
    claimed: BTreeSet<SessionId>,
    /// Channel moves granted while the player's own `$` line that asked for them is not answered: carried out once it
    /// is ([`Simulator::answer_line`]), as the host does.
    granted: BTreeMap<SessionId, ChannelId>,
    /// The session whose `$` line runs now ([`Simulator::begin_line`]), until its answer.
    line: Option<SessionId>,
    /// The session whose `$` line's command a shard runs now, on the player's own shard ([`Simulator::command_on`]).
    asking: Option<SessionId>,
    /// Sessions whose channel move (waiting for a save, or granted) waits for the answer of the player's own `$` line
    /// that asked for it.
    line_moves: BTreeSet<SessionId>,
    /// The line put in a client's inbox after the step output that holds a map join ([`Simulator::mark_join_ends`]).
    join_end: Option<&'static str>,
    queues: Queues,
    store: SimStore,
    pending_saves: Vec<PendingSave>,
    /// The barriers (joint saves, saves with realm rows) not stored yet, in the order submitted (the host's save worker
    /// keeps them the same way: `runtime::saves`).
    barriers: Vec<SimBarrier>,
    /// The realm coordinator.
    realm: realm::Realm,
    /// The realm's inbox for the next realm step.
    realm_inbox: Vec<realm::RealmInbound>,
    transcript: Transcript,
    events: Vec<HostEvent>,
    replies: BTreeMap<u64, Result<String, CommandError>>,
    next_session: u64,
    next_command: u64,
    /// The next item number the simulator hands out: from 1, as the in-memory store (D66).
    next_item: u64,
}

impl Simulator {
    /// A simulator of `config` running the systems of `registry`.
    #[must_use]
    pub fn new(content: Arc<Content>, registry: Arc<Registry>, config: &SimConfig) -> Self {
        let assigned = assign_channels(&config.channels, config.shards);
        let mut shard_of = BTreeMap::new();
        let shards = assigned
            .into_iter()
            .zip(0u16..)
            .map(|(channels, index)| {
                for &channel in &channels {
                    shard_of.insert(channel, usize::from(index));
                }
                let shard_config = ShardConfig {
                    index,
                    channels,
                    seed: config.seed,
                    tick_ms: config.tick_ms,
                    wall_start_us: 0,
                };
                SimShard {
                    shard: Shard::new(shard_config, Arc::clone(&content), Arc::clone(&registry)),
                    inbox: VecDeque::new(),
                }
            })
            .collect();
        Self {
            now: GameTime::ZERO,
            shards,
            shard_of,
            sessions: BTreeMap::new(),
            held: BTreeMap::new(),
            moves: BTreeMap::new(),
            moved: BTreeMap::new(),
            claimed: BTreeSet::new(),
            granted: BTreeMap::new(),
            line: None,
            asking: None,
            line_moves: BTreeSet::new(),
            join_end: None,
            queues: Queues::default(),
            store: SimStore::new(),
            pending_saves: Vec::new(),
            barriers: Vec::new(),
            realm: realm::Realm::new(),
            realm_inbox: Vec::new(),
            transcript: Transcript::default(),
            events: Vec::new(),
            replies: BTreeMap::new(),
            next_session: 1,
            next_command: 1,
            next_item: 1,
        }
        .with_first_item_blocks()
    }

    /// Each shard's first block of item numbers and its day, as the host sends them at the start.
    fn with_first_item_blocks(mut self) -> Self {
        for index in 0..self.shards.len() {
            self.grant_item_ids(index, world::items::ITEM_ID_BLOCK);
            self.push(index, Inbound::DayChanged { day: FIRST_DAY });
        }
        self
    }

    /// A new day begins on every shard (`Inbound::DayChanged`): what the host sends at `[world] day_starts_at`.
    pub fn change_day(&mut self, day: u32) {
        for index in 0..self.shards.len() {
            self.push(index, Inbound::DayChanged { day });
        }
    }

    /// The next item number the simulator would hand out (fixtures number their items from it).
    #[must_use]
    pub const fn next_item_id(&self) -> u64 {
        self.next_item
    }

    /// The item numbers below `next` are taken (a fixture's items): blocks count on from it.
    pub fn use_item_ids(&mut self, next: u64) {
        self.next_item = self.next_item.max(next);
    }

    /// Hands `count` item numbers to a shard's inbox, counting on from the last block.
    fn grant_item_ids(&mut self, index: usize, count: u32) {
        let first = self.next_item;
        self.next_item += u64::from(count);
        self.push(
            index,
            Inbound::ItemIds {
                runs: vec![world::items::IdRun { first, count }].into_boxed_slice(),
            },
        );
    }

    /// A simulator running the game's systems (`game::registry`), as the server does.
    ///
    /// # Errors
    /// [`RegistryErrors`] when the systems' registrations conflict.
    pub fn with_game(content: Arc<Content>, config: SimConfig) -> Result<Self, RegistryErrors> {
        Ok(Self::new(content, Arc::new(game::registry()?), &config))
    }

    /// The virtual time.
    #[must_use]
    pub const fn now(&self) -> GameTime {
        self.now
    }

    /// The character store.
    #[must_use]
    pub const fn store(&self) -> &SimStore {
        &self.store
    }

    /// The realm coordinator, to inspect.
    #[must_use]
    pub const fn realm(&self) -> &realm::Realm {
        &self.realm
    }

    /// The realm coordinator, to record it (`realm::Realm::start_recording`).
    pub fn realm_mut(&mut self) -> &mut realm::Realm {
        &mut self.realm
    }

    /// The character store, to add characters or carry it to another simulator.
    pub fn store_mut(&mut self) -> &mut SimStore {
        &mut self.store
    }

    /// A shard, to inspect its world.
    #[must_use]
    pub fn shard(&self, index: usize) -> Option<&Shard> {
        self.shards.get(index).map(|s| &s.shard)
    }

    /// A shard, to attach a read log or run its checkers (`shard::Shard::attach_read_log`, the probe).
    pub fn shard_mut(&mut self, index: usize) -> Option<&mut Shard> {
        self.shards.get_mut(index).map(|s| &mut s.shard)
    }

    /// Commits a content version to every shard, as the host does (`docs/spec/content/reload.md` §4): each takes it
    /// as its next inbox message ([`Inbound::Commit`]: it switches at once and queues the reconcile work of `diff`),
    /// then the simulator steps at the current time until no shard has reconcile work left and everything it asked
    /// ran and was flushed. `diff` is what changed from the version the shards run on (`content::prepare` gives
    /// both; `content::Versions::commit` too).
    ///
    /// # Errors
    /// [`SimError::Codec`]; [`SimError::Unsettled`] when reconcile work is still queued after [`DRAIN_BATCHES`]
    /// steps (the shards switched all the same).
    pub fn commit_content(&mut self, content: Arc<Content>, diff: Arc<Diff>) -> Result<(), SimError> {
        for index in 0..self.shards.len() {
            let commit = Commit {
                content: Arc::clone(&content),
                diff: Arc::clone(&diff),
            };
            self.push(index, Inbound::Commit(commit));
        }
        for _ in 0..DRAIN_BATCHES {
            self.step()?;
            if self.shards.iter().all(|s| s.shard.reconciles_pending() == 0) {
                // The shards run the version: the realm's listings take its search keys, as the host does once the
                // commit settled (review R1-10).
                if runtime::bazaar_keys_touched(&diff) {
                    let keys = runtime::bazaar_reindex(&self.realm, &content);
                    if !keys.is_empty() {
                        self.realm_inbox.push(realm::RealmInbound::ReindexBazaar { keys });
                        self.step()?;
                    }
                }
                return Ok(());
            }
        }
        Err(SimError::Unsettled)
    }

    /// What committing `content` (its `diff` from the version the shards run on) would touch, shard by shard: the
    /// live part of a dry run (`shard::Shard::impact`). Changes nothing.
    #[must_use]
    pub fn impact(&self, content: &Content, diff: &Diff) -> Vec<Impact> {
        self.shards.iter().map(|s| s.shard.impact(content, diff)).collect()
    }

    /// Every checker of every shard on the state the reconcilers keep (`content.check`): the violations, shard by
    /// shard in order; empty when the world agrees with the version it runs on.
    pub fn check_content(&mut self) -> Vec<Violation> {
        self.shards.iter_mut().flat_map(|s| s.shard.check_content()).collect()
    }

    /// Starts recording the shard of `channel` (`docs/spec/toolkit/recorder.md`): between two calls the simulator
    /// has flushed everything, so the recording starts from a clean step.
    ///
    /// # Errors
    /// [`SimError::NoSuchChannel`]; the shard's [`shard::RecordError`] inside.
    pub fn start_recording(&mut self, channel: ChannelId) -> Result<Result<(), shard::RecordError>, SimError> {
        let index = *self.shard_of.get(&channel).ok_or(SimError::NoSuchChannel(channel))?;
        let sim_shard = self.shards.get_mut(index).ok_or(SimError::NoSuchChannel(channel))?;
        Ok(sim_shard.shard.start_recording())
    }

    /// Stops the recording of the shard of `channel` and hands it over; `None` when none runs.
    ///
    /// # Errors
    /// [`SimError::NoSuchChannel`].
    pub fn stop_recording(&mut self, channel: ChannelId) -> Result<Option<shard::Recording>, SimError> {
        let index = *self.shard_of.get(&channel).ok_or(SimError::NoSuchChannel(channel))?;
        let sim_shard = self.shards.get_mut(index).ok_or(SimError::NoSuchChannel(channel))?;
        Ok(sim_shard.shard.stop_recording())
    }

    /// The shard of a channel.
    #[must_use]
    pub fn shard_of(&self, channel: ChannelId) -> Option<&Shard> {
        self.shard(*self.shard_of.get(&channel)?)
    }

    /// The transcript so far.
    #[must_use]
    pub const fn transcript(&self) -> &Transcript {
        &self.transcript
    }

    /// What the shards asked of the host so far.
    #[must_use]
    pub fn events(&self) -> &[HostEvent] {
        &self.events
    }

    /// Faults contained so far.
    pub fn faults(&self) -> impl Iterator<Item = &FaultReport> {
        self.events.iter().filter_map(|event| match event {
            HostEvent::Fault(report) => Some(report),
            _ => None,
        })
    }

    /// A client enters the world with a stored character (the lobby's hand-over), and the simulator steps. Its
    /// session numbers count from 1 in the order clients enter. The character is the account's in slot 0.
    ///
    /// # Errors
    /// [`SimError::NoSuchCharacter`], [`SimError::NoSuchChannel`].
    pub fn enter(&mut self, login: Login) -> Result<SessionId, SimError> {
        self.enter_from(login, CharacterSlot::new(0))
    }

    /// [`Simulator::enter`] with the character of `slot` of its account: the slot a channel move names in `mz`.
    ///
    /// # Errors
    /// [`SimError::NoSuchCharacter`], [`SimError::NoSuchChannel`].
    pub fn enter_from(&mut self, login: Login, slot: CharacterSlot) -> Result<SessionId, SimError> {
        let character: CharacterRecord = self
            .store
            .get(login.character)
            .cloned()
            .ok_or(SimError::NoSuchCharacter(login.character))?;
        let index = *self
            .shard_of
            .get(&login.channel)
            .ok_or(SimError::NoSuchChannel(login.channel))?;
        let session = SessionId::new(self.next_session);
        self.next_session += 1;
        // The client's first packet number is random in the game; here it depends on the session only.
        let first_number = u16::try_from(session.get() * 1000 % 60_000).unwrap_or(0);
        let fake = FakeSession::new(login.region.codepage(), first_number);
        self.sessions.insert(session, (index, fake));
        self.held.insert(
            session,
            Held {
                character: login.character,
                slot,
                channel: login.channel,
            },
        );
        self.push(
            index,
            Inbound::Enter {
                session,
                account: login.account,
                role: login.role,
                character,
                save_floor: 0,
                channel: login.channel,
                region: login.region,
            },
        );
        self.step()?;
        Ok(session)
    }

    /// A client sends packet lines; the simulator steps once they are all queued.
    ///
    /// A line the server's codec refuses ends the connection, as on the wire: the lines accepted before it still
    /// reach the world, then the client is closed and its exit queued, and the simulator steps before the error is
    /// returned.
    ///
    /// # Errors
    /// [`SimError::NoSuchClient`], [`SimError::Closed`], [`SimError::Codec`].
    pub fn send(&mut self, session: SessionId, lines: &[&str]) -> Result<(), SimError> {
        let now = self.now;
        let (index, fake) = self.sessions.get_mut(&session).ok_or(SimError::NoSuchClient(session))?;
        if fake.closed {
            return Err(SimError::Closed(session));
        }
        let index = *index;
        let batch = self.queues.batches.entry(session).or_default();
        let was_empty = batch.is_empty();
        let transcript = &mut self.transcript;
        let mut refused = None;
        for line in lines {
            transcript.push(now, session, Direction::Sent, line);
            if let Err(error) = fake.client_to_server(line, &mut |text| batch.push(text)) {
                refused = Some(error);
                break;
            }
        }
        if refused.is_some() {
            fake.closed = true;
        }
        if was_empty && !batch.is_empty() {
            self.push(index, Inbound::Packets { session });
        }
        if let Some(error) = refused {
            self.transcript
                .push(now, session, Direction::Closed, "the codec refused a line");
            self.push(index, Inbound::Exit { session });
            self.step()?;
            return Err(SimError::Codec(error));
        }
        self.step()
    }

    /// From now on, puts `marker` in a client's inbox (not in the transcript) after each step's output to it that holds
    /// a map join (a `c_info`): a reader knows where the join ends, at the place where a development host writes
    /// `runtime::JOIN_END` for a character named by `packets.mark_joins` (the scenario runner's boundary in both
    /// modes).
    pub fn mark_join_ends(&mut self, marker: &'static str) {
        self.join_end = Some(marker);
    }

    /// The `$` lines the shards' sessions sent since the last call, taken out of their batches as the host takes them
    /// (they never reach a packet handler): the caller runs each through the command front end between
    /// [`Simulator::begin_line`] and [`Simulator::answer_line`].
    pub fn take_command_lines(&mut self) -> Vec<(SessionId, Box<str>)> {
        core::mem::take(&mut self.queues.commands)
    }

    /// A `$` line of `session` taken out with [`Simulator::take_command_lines`] runs now, until
    /// [`Simulator::answer_line`]: a channel move that a command run for it on its own shard asks for its own player
    /// waits for the line's answer, as the host's does (`docs/spec/world/channels.md` §1 step 6).
    pub fn begin_line(&mut self, session: SessionId) {
        self.line = Some(session);
    }

    /// Answers the `$` line of `session` that runs ([`Simulator::begin_line`]): its chat packets (none for a silent
    /// answer) go to the client from the host. A channel move the line asked for its own player, granted meanwhile,
    /// goes out after them (`mz`, `it`, the end of the connection), as the host does; the player's other lines are
    /// not waited for.
    ///
    /// # Errors
    /// [`SimError::NoSuchClient`], [`SimError::Codec`].
    pub fn answer_line(&mut self, session: SessionId, packets: &[String]) -> Result<(), SimError> {
        for packet in packets {
            self.send_from_host(session, packet)?;
        }
        if self.line == Some(session) {
            self.line = None;
        }
        if self.line_moves.remove(&session)
            && let Some(channel) = self.granted.remove(&session)
        {
            self.carry_out_move(session, channel);
            self.step()?;
        }
        Ok(())
    }

    /// Sends a packet to a client from the host, outside a shard's step (the answer to a `$` line), through the real
    /// codec into the client's inbox and the transcript. Nothing when the client's connection is closed.
    ///
    /// # Errors
    /// [`SimError::NoSuchClient`], [`SimError::Codec`].
    pub fn send_from_host(&mut self, session: SessionId, text: &str) -> Result<(), SimError> {
        let (_, fake) = self.sessions.get_mut(&session).ok_or(SimError::NoSuchClient(session))?;
        if fake.closed {
            return Ok(());
        }
        let mut bytes = Vec::new();
        fake.encode_from_server(text, &mut bytes);
        let (now, transcript) = (self.now, &mut self.transcript);
        fake.receive(&bytes, &mut |text| {
            transcript.push(now, session, Direction::Received, text)
        })?;
        Ok(())
    }

    /// The address the simulator publishes for `channel` (the host's `Runtime::publish_channels`): `127.0.0.1` on
    /// [`CHANNEL_PORT_BASE`] plus the channel's number less one. `mz` carries it.
    #[must_use]
    pub fn channel_address(channel: ChannelId) -> SocketAddrV4 {
        let port = CHANNEL_PORT_BASE.saturating_add(u16::from(channel.get()).saturating_sub(1));
        SocketAddrV4::new(Ipv4Addr::LOCALHOST, port)
    }

    /// The channel a session was sent to by a granted channel move, if any.
    #[must_use]
    pub fn moved_to(&self, session: SessionId) -> Option<ChannelId> {
        self.moved.get(&session).copied()
    }

    /// Uses the ticket of the channel move `session` was granted, as a client's `DAC` on the target channel does: the
    /// channel the first time, `None` once it was used (the lobby takes a ticket once,
    /// `docs/spec/connection/sessions.md` §3.1) or when there was no move.
    pub fn claim_move(&mut self, session: SessionId) -> Option<ChannelId> {
        let channel = self.moved_to(session)?;
        self.claimed.insert(session).then_some(channel)
    }

    /// The shard (from 0) that owns `channel`.
    #[must_use]
    pub fn shard_index(&self, channel: ChannelId) -> Option<usize> {
        self.shard_of.get(&channel).copied()
    }

    /// A client's connection ends (the lobby reports the exit); the simulator steps.
    ///
    /// # Errors
    /// [`SimError::NoSuchClient`].
    pub fn disconnect(&mut self, session: SessionId) -> Result<(), SimError> {
        let (index, fake) = self.sessions.get_mut(&session).ok_or(SimError::NoSuchClient(session))?;
        let index = *index;
        if !fake.closed {
            fake.closed = true;
            self.transcript
                .push(self.now, session, Direction::Closed, "client left");
            self.push(index, Inbound::Exit { session });
        }
        self.step()
    }

    /// How many shards it runs.
    #[must_use]
    pub fn shard_count(&self) -> usize {
        self.shards.len()
    }

    /// Runs a command on the shard of `channel` and returns its answer.
    ///
    /// # Errors
    /// [`SimError::NoSuchChannel`], or [`SimError::NoReply`] if the shard is stopped.
    pub fn command(
        &mut self,
        channel: ChannelId,
        name: &str,
        args: &str,
        caller: CommandCaller,
    ) -> Result<Result<String, CommandError>, SimError> {
        let index = *self.shard_of.get(&channel).ok_or(SimError::NoSuchChannel(channel))?;
        self.command_on(index, name, args, caller)
    }

    /// Runs a command on shard `index` (from 0, [`Simulator::shard_count`]) and returns its answer: what a host does
    /// for a command that reaches every shard (`docs/spec/toolkit/commands.md` §3).
    ///
    /// # Errors
    /// [`SimError::NoReply`] if there is no such shard or it is stopped.
    pub fn command_on(
        &mut self,
        index: usize,
        name: &str,
        args: &str,
        caller: CommandCaller,
    ) -> Result<Result<String, CommandError>, SimError> {
        if index >= self.shards.len() {
            return Err(SimError::NoReply);
        }
        let id = self.next_command;
        self.next_command += 1;
        // Run for the player whose line runs ([`Simulator::begin_line`]): a move it asks for that player waits for
        // the line's answer.
        self.asking = match caller {
            CommandCaller::Session(session) if self.line == Some(session) => Some(session),
            _ => None,
        };
        self.push(
            index,
            Inbound::Command {
                id: CommandId(id),
                name: name.into(),
                args: args.into(),
                caller,
            },
        );
        let stepped = self.step();
        self.asking = None;
        stepped?;
        self.replies.remove(&id).ok_or(SimError::NoReply)
    }

    /// The packets a client received since the last call, oldest first.
    ///
    /// # Errors
    /// [`SimError::NoSuchClient`].
    pub fn received(&mut self, session: SessionId) -> Result<Vec<String>, SimError> {
        let (_, fake) = self.sessions.get_mut(&session).ok_or(SimError::NoSuchClient(session))?;
        Ok(fake.inbox.drain(..).collect())
    }

    /// Whether a client's connection is closed (it left, or the world disconnected it).
    #[must_use]
    pub fn is_closed(&self, session: SessionId) -> bool {
        self.sessions.get(&session).is_none_or(|(_, fake)| fake.closed)
    }

    /// Moves the virtual clock forward by `ms`, stopping at every deadline on the way (timers, ticks), so everything
    /// due fires at its own time.
    ///
    /// # Errors
    /// [`SimError::Codec`].
    pub fn advance(&mut self, ms: u64) -> Result<(), SimError> {
        let target = self.now.plus_millis(ms);
        // Steps at one time in a row: timers due now that one step's budget left over. A system that schedules
        // itself at zero delay forever would never let time move; it is stopped here.
        let mut stuck = 0;
        loop {
            self.step()?;
            let next = self.shards.iter_mut().filter_map(|s| s.shard.next_deadline()).min();
            match next {
                Some(next) if next > target => break,
                Some(next) if next > self.now => {
                    self.now = next;
                    stuck = 0;
                }
                Some(_) if stuck < ROUNDS => stuck += 1,
                _ => break,
            }
        }
        self.now = target;
        self.step()
    }

    /// Moves the virtual clock forward by `ms` in one jump, as a live server's `time.advance` moves its frozen clock:
    /// everything due by then runs once, at the new time (a recurring timer runs once however many of its intervals
    /// passed, and is scheduled again from the new time; ticks missed are skipped), then the simulator steps until
    /// the world is idle and nothing is due any more at that time (a step's timer budget can leave work due), as a
    /// live shard drains a clock change before it answers. [`Simulator::advance`] instead stops at every deadline on
    /// the way.
    ///
    /// # Errors
    /// [`SimError::Codec`]; [`SimError::Unsettled`] when work is still due after [`DRAIN_BATCHES`] steps (the clock
    /// moved all the same, and the work goes on at the next call).
    pub fn jump(&mut self, ms: u64) -> Result<(), SimError> {
        self.now = self.now.plus_millis(ms);
        for _ in 0..DRAIN_BATCHES {
            self.step()?;
            let now = self.now;
            if !self
                .shards
                .iter_mut()
                .any(|s| s.shard.next_deadline().is_some_and(|due| due <= now))
            {
                return Ok(());
            }
        }
        Err(SimError::Unsettled)
    }

    /// Stops every shard (each saves and lets go of its players), then applies the last saves.
    ///
    /// # Errors
    /// [`SimError::Codec`].
    pub fn shutdown(&mut self) -> Result<(), SimError> {
        for index in 0..self.shards.len() {
            self.push(index, Inbound::Shutdown);
        }
        self.step()
    }

    /// Runs the shards at the current time until nothing is left to do: inbox messages, due timers and ticks, then
    /// the output and the host's part (saves applied to the store and answered, disconnects turned into exits).
    ///
    /// # Errors
    /// [`SimError::Codec`] when a client cannot read what the world sent.
    pub fn step(&mut self) -> Result<(), SimError> {
        for _ in 0..ROUNDS {
            self.apply_saves();
            let mut busy = false;
            for index in 0..self.shards.len() {
                busy |= self.run_shard(index)?;
            }
            busy |= self.run_realm();
            if !busy && self.pending_saves.is_empty() && self.realm_inbox.is_empty() {
                return Ok(());
            }
        }
        Ok(())
    }

    /// The realm's part of a round: what the shards sent it this round, in shard order and then the order sent, and the
    /// save answers of its operations; its answers go into the shards' inboxes. Whether it had anything to do.
    fn run_realm(&mut self) -> bool {
        if self.realm_inbox.is_empty() {
            return false;
        }
        let now = realm::Tick(self.now.as_millis());
        for message in core::mem::take(&mut self.realm_inbox) {
            for out in self.realm.handle(message, now) {
                match out {
                    realm::RealmOutbound::ToShard { shard, answer } => {
                        self.push(usize::from(shard), Inbound::Realm(answer));
                    }
                    realm::RealmOutbound::Persist(write) => {
                        self.store.apply_realm(&write);
                        // A disbanding stored: its name is free again (the host's write-behind says so the same way).
                        if let Some(family) = write.disbands() {
                            self.realm_inbox.push(realm::RealmInbound::FamilyDisbanded { family });
                        }
                    }
                    // The store answers at once, after every write before it (the host's write-behind order): read
                    // by the next realm step.
                    realm::RealmOutbound::Load(character) => {
                        let relations = self.store.named_relations(character);
                        self.realm_inbox
                            .push(realm::RealmInbound::Loaded { character, relations });
                    }
                    // As a load: answered at once, read by the next realm step.
                    realm::RealmOutbound::Mail(job) => {
                        let done = self.store.mail_job(job);
                        self.realm_inbox.push(realm::RealmInbound::Mail(done));
                    }
                    realm::RealmOutbound::Fault(fault) => self.events.push(HostEvent::RealmFault(fault)),
                }
            }
        }
        true
    }

    fn push(&mut self, index: usize, message: Inbound) {
        if let Some(shard) = self.shards.get_mut(index) {
            shard.inbox.push_back(message);
        }
    }

    /// One round of one shard; whether it had anything to do.
    fn run_shard(&mut self, index: usize) -> Result<bool, SimError> {
        let now = self.now;
        let Some(sim_shard) = self.shards.get_mut(index) else {
            return Ok(false);
        };
        let mut busy = !sim_shard.inbox.is_empty();
        while let Some(message) = sim_shard.inbox.pop_front() {
            sim_shard.shard.handle(message, now, &mut self.queues);
        }
        busy |= sim_shard.shard.reconciles_pending() > 0;
        sim_shard.shard.run_reconciles(now);
        sim_shard.shard.run_due_timers(now);
        sim_shard.shard.tick_active_maps(now);

        let sessions = &mut self.sessions;
        let transcript = &mut self.transcript;
        let join_end = self.join_end;
        let mut failure = None;
        sim_shard.shard.flush_output(&mut |flushed| {
            busy = true;
            let Some((_, fake)) = sessions.get_mut(&flushed.session) else {
                return;
            };
            if fake.closed {
                return;
            }
            let session = flushed.session;
            let mut joined = false;
            let seen = &mut |text: &str| {
                joined |= game_api::header_of(text) == "c_info";
                transcript.push(now, session, Direction::Received, text);
            };
            if let Err(error) = fake.receive(flushed.bytes, seen) {
                failure = Some(error);
            }
            if joined && let Some(marker) = join_end {
                fake.inbox.push_back(marker.to_owned());
            }
        });
        if let Some(error) = failure {
            return Err(error.into());
        }
        let outbound: Vec<Outbound> = sim_shard.shard.drain_outbound().collect();
        busy |= !outbound.is_empty();
        for message in outbound {
            self.host(index, message);
        }
        Ok(busy)
    }

    /// The host's part of an outbound message.
    fn host(&mut self, index: usize, message: Outbound) {
        match message {
            Outbound::Save {
                character,
                session,
                snapshot,
                version,
            } => self.pending_saves.push(PendingSave::Single(
                index,
                Box::new(shard::SavePart {
                    character,
                    session,
                    snapshot,
                    version,
                }),
            )),
            Outbound::SaveJoint { saves, .. } => self.pending_saves.push(PendingSave::Joint(index, saves)),
            Outbound::SaveWith { save, realm, op_id } => {
                self.pending_saves.push(PendingSave::With(index, save, op_id, realm));
            }
            Outbound::Abandoned { op_id } => self.realm_inbox.push(realm::RealmInbound::WriteDone {
                op: op_id,
                result: realm::WriteResult::Abandoned,
            }),
            // The simulator's realm inbox has no bound: it never refuses (the runtime's does, `inbox_limit`).
            Outbound::Realm { request } => self.realm_inbox.push(realm::RealmInbound::Request {
                shard: u16::try_from(index).unwrap_or(u16::MAX),
                request,
            }),
            Outbound::Refused { session, .. } => self.close(session, "refused"),
            Outbound::Disconnect { session, .. } => {
                // The connection ends; the lobby reports the exit to the world.
                if !self.is_closed(session) {
                    self.close(session, "disconnected by the world");
                    self.push(index, Inbound::Exit { session });
                }
            }
            Outbound::Left {
                session,
                character,
                final_save,
            } => self.events.push(HostEvent::Left {
                session,
                character,
                final_save,
            }),
            Outbound::ChannelMove {
                session,
                channel,
                after_save,
            } => {
                self.events.push(HostEvent::ChannelMove { session, channel });
                self.move_channel(session, channel, after_save);
            }
            Outbound::Reply { id, result } => {
                self.replies.insert(id.0, result);
            }
            Outbound::Fault(report) => self.events.push(HostEvent::Fault(report)),
            Outbound::Stopped => {}
            Outbound::ItemIds { count } => self.grant_item_ids(index, count),
        }
    }

    fn close(&mut self, session: SessionId, why: &str) {
        if let Some((_, fake)) = self.sessions.get_mut(&session)
            && !fake.closed
        {
            fake.closed = true;
            self.transcript.push(self.now, session, Direction::Closed, why);
        }
    }

    /// The shard asks to move a session to `channel` once `after_save` is answered, as the host does
    /// (`docs/spec/world/channels.md` §1-2): a session closed or moving already, or a channel no shard owns, takes no
    /// move; otherwise it waits for the save, or is granted at once.
    fn move_channel(&mut self, session: SessionId, channel: ChannelId, after_save: Option<u64>) {
        let moving = self.moves.contains_key(&session)
            || self.moved.contains_key(&session)
            || self.granted.contains_key(&session);
        if self.is_closed(session) || moving || !self.shard_of.contains_key(&channel) {
            return;
        }
        if self.asking == Some(session) {
            self.line_moves.insert(session);
        }
        match after_save {
            Some(version) => {
                self.moves.insert(session, (channel, version));
            }
            None => self.grant_move(session, channel),
        }
    }

    /// A granted move: the lobby's ticket refuses the session's own channel; otherwise the client gets `mz` with the
    /// channel's address and its slot, then `it 3`, and its connection ends, which the world hears as an exit. While
    /// the player's own `$` line that asked for it is not answered, the move waits for it ([`Simulator::answer_line`]).
    fn grant_move(&mut self, session: SessionId, channel: ChannelId) {
        let Some(held) = self.held.get(&session).copied() else {
            self.line_moves.remove(&session);
            return;
        };
        if self.is_closed(session) || held.channel == channel {
            self.line_moves.remove(&session);
            return;
        }
        if self.line_moves.contains(&session) {
            self.granted.insert(session, channel);
            return;
        }
        self.carry_out_move(session, channel);
    }

    /// Sends a granted move's `mz` and `it`, then ends the connection.
    fn carry_out_move(&mut self, session: SessionId, channel: ChannelId) {
        let (Some(held), Some(&(index, _))) = (self.held.get(&session).copied(), self.sessions.get(&session)) else {
            return;
        };
        if self.is_closed(session) {
            return;
        }
        for line in runtime::channel_move_packets(Self::channel_address(channel), held.slot) {
            // Two short ASCII lines of the server's own packets: the client's codec reads them.
            let _ = self.send_from_host(session, &line);
        }
        self.moved.insert(session, channel);
        self.events.push(HostEvent::Moved { session, channel });
        self.close(session, "moved to another channel");
        self.push(index, Inbound::Exit { session });
    }

    /// Applies the saves of the last round to the store and answers the shards; a channel move waiting for one of them
    /// goes on when it is written, and is cancelled when it is not. Joint saves and saves with realm rows are barriers,
    /// as the host's save worker keeps them (`runtime::saves`): a later save of one of their characters joins the last
    /// barrier it is in, and a barrier that failed stays until a new save (or a new barrier) of its characters writes
    /// it again; every earlier barrier of the character is written again then too, so none blocks the later ones for
    /// good (review R1-2).
    fn apply_saves(&mut self) {
        for pending in core::mem::take(&mut self.pending_saves) {
            match pending {
                PendingSave::Single(index, part) => {
                    let joined = self
                        .barriers
                        .iter()
                        .rposition(|barrier| barrier.parts.iter().any(|(_, p)| p.character == part.character));
                    if let Some(at) = joined {
                        self.unpark(&[part.character], at);
                        if let Some(barrier) = self.barriers.get_mut(at)
                            && let Some(slot) = barrier.parts.iter_mut().find(|(_, p)| p.character == part.character)
                        {
                            let (old_index, older) = core::mem::replace(slot, (index, *part));
                            barrier.fresh = true;
                            self.push(
                                old_index,
                                Inbound::SaveDone {
                                    character: older.character,
                                    session: older.session,
                                    version: older.version,
                                    result: Ok(shard::Saved::Superseded),
                                },
                            );
                        }
                        continue;
                    }
                    let applied = self.store.save(part.character, part.snapshot, part.version).is_ok();
                    self.saved(index, part.character, part.session, part.version, applied);
                }
                PendingSave::Joint(index, parts) => {
                    let [a, b] = *parts;
                    self.unpark(&[a.character, b.character], self.barriers.len());
                    self.barriers.push(SimBarrier {
                        parts: vec![(index, a), (index, b)],
                        realm: None,
                        fresh: true,
                    });
                }
                PendingSave::With(index, part, op, write) => {
                    self.unpark(&[part.character], self.barriers.len());
                    self.barriers.push(SimBarrier {
                        parts: vec![(index, *part)],
                        realm: Some((op, write)),
                        fresh: true,
                    });
                }
            }
        }
        self.write_barriers();
    }

    /// Marks every barrier before `before` with one of `characters` to be written again.
    fn unpark(&mut self, characters: &[CharacterId], before: usize) {
        for barrier in self.barriers.iter_mut().take(before) {
            if barrier.parts.iter().any(|(_, p)| characters.contains(&p.character)) {
                barrier.fresh = true;
            }
        }
    }

    /// Writes the barriers with something new, in the order submitted; one of a character whose earlier barrier is
    /// still not stored waits behind it.
    fn write_barriers(&mut self) {
        let mut blocked: BTreeSet<CharacterId> = BTreeSet::new();
        let mut kept = Vec::new();
        for mut barrier in core::mem::take(&mut self.barriers) {
            let characters: Vec<CharacterId> = barrier.parts.iter().map(|(_, p)| p.character).collect();
            if !barrier.fresh || characters.iter().any(|c| blocked.contains(c)) {
                blocked.extend(characters);
                kept.push(barrier);
                continue;
            }
            barrier.fresh = false;
            let stored = match (barrier.parts.as_slice(), &barrier.realm) {
                ([(_, a), (_, b)], _) => self.store.save_joint(&[a.clone(), b.clone()]).is_ok(),
                ([(_, part)], Some((_, write))) => self.store.save_with(part, write).is_ok(),
                ([(_, part)], None) => self
                    .store
                    .save(part.character, part.snapshot.clone(), part.version)
                    .is_ok(),
                _ => false,
            };
            for (index, part) in &barrier.parts {
                self.saved(*index, part.character, part.session, part.version, stored);
            }
            if let Some((op, _)) = &barrier.realm {
                self.realm_inbox.push(realm::RealmInbound::WriteDone {
                    op: *op,
                    result: if stored {
                        realm::WriteResult::Stored
                    } else {
                        realm::WriteResult::Failed
                    },
                });
            }
            if !stored {
                blocked.extend(characters);
                kept.push(barrier);
            }
        }
        self.barriers = kept;
    }

    /// A save of `character` was written (`applied`) or refused: the event, the shard's answer, and the channel moves
    /// waiting for it.
    fn saved(&mut self, index: usize, character: CharacterId, session: SessionId, version: u64, applied: bool) {
        self.events.push(HostEvent::Saved {
            character,
            version,
            applied,
        });
        let waiting: Vec<(SessionId, ChannelId)> = self
            .moves
            .iter()
            .filter(|(session, (_, after))| {
                *after <= version && self.held.get(session).is_some_and(|held| held.character == character)
            })
            .map(|(&session, &(channel, _))| (session, channel))
            .collect();
        // The shard hears the answer first, then the move goes on (its exit follows), as the host does.
        let result = if applied {
            Ok(shard::Saved::Stored(version))
        } else {
            Err(shard::SaveFailed)
        };
        self.push(
            index,
            Inbound::SaveDone {
                character,
                session,
                version,
                result,
            },
        );
        for (session, channel) in waiting {
            self.moves.remove(&session);
            if applied {
                self.grant_move(session, channel);
            } else {
                self.line_moves.remove(&session);
            }
        }
    }
}

/// Runs `scenario` on two simulators made by `make` and compares their transcripts (plan §15.5: every scenario runs
/// twice and the transcripts must be equal). Returns the first one.
///
/// # Errors
/// The [`Divergence`] between the two runs, or the simulator's error.
pub fn run_twice(
    make: impl Fn() -> Simulator,
    scenario: impl Fn(&mut Simulator) -> Result<(), SimError>,
) -> Result<Transcript, RunTwiceError> {
    let mut first = make();
    scenario(&mut first).map_err(RunTwiceError::Sim)?;
    let mut second = make();
    scenario(&mut second).map_err(RunTwiceError::Sim)?;
    match first.transcript().divergence(second.transcript()) {
        None => Ok(first.transcript),
        Some(divergence) => Err(RunTwiceError::Diverged(divergence)),
    }
}

/// Why [`run_twice`] failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RunTwiceError {
    /// A run failed.
    Sim(SimError),
    /// The two runs differ.
    Diverged(Divergence),
}

impl fmt::Display for RunTwiceError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Sim(error) => error.fmt(f),
            Self::Diverged(divergence) => divergence.fmt(f),
        }
    }
}

impl std::error::Error for RunTwiceError {}
