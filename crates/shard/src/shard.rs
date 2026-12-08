//! [`Shard`]: the deterministic core of one shard thread. The host (`runtime`, real clock) and the simulator
//! (`testkit`, virtual clock) drive the same core through the same calls (`docs/spec/world/runtime.md`, "The step").

use crate::config::ShardConfig;
use crate::message::{
    CommandCaller, CommandId, FaultReport, Inbound, Outbound, PacketBatch, PacketQueues, SaveFailed, Saved,
};
use crate::record::{ContentStamp, Event, RECORDING_LIMIT, RecordError, Recorder, Recording, RecordingHeader};
use crate::reload::Reconciling;
use content::{Content, ReadLog, View};
use game_api::{ENGINE, EngineReads, Pins, Queue, Registry, Scheduled, TimerEdits};
use ids::CharacterId;
use std::collections::BTreeMap;
use std::sync::Arc;
use world::{Flushed, GameTime, MapInstanceId, PlayerKey, Rng, SessionId, TimerKey, Timers, World};

/// The engine's own timers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum EngineTimer {
    /// A warm map instance is dropped unless a player arrived since it went warm (its warm epoch).
    WindDown { instance: MapInstanceId, epoch: u32 },
    /// A player's periodic save.
    Save { player: PlayerKey },
    /// A player's held answer whose save failed: its save is sent again (D141).
    DurableRetry { player: PlayerKey },
}

/// Counters of what a shard did, for metrics.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ShardStats {
    /// Client packets dispatched to a handler.
    pub packets: u64,
    /// Client packets whose header no system handles.
    pub unknown_packets: u64,
    /// Client packets a handler refused ([`game_api::PacketError`]).
    pub refused_packets: u64,
    /// Requests that named a player, map or cell that was not there.
    pub stale_requests: u64,
    /// Faults contained.
    pub faults: u64,
    /// Timers fired (engine and systems).
    pub timers: u64,
}

/// What the shard lends every dispatch: content and registry, read-only.
#[derive(Debug)]
pub(crate) struct Env {
    pub(crate) config: ShardConfig,
    pub(crate) content: Arc<Content>,
    pub(crate) registry: Arc<Registry>,
    /// Where views note their reads, while the probe has one attached.
    pub(crate) read_log: Option<Box<ReadLog>>,
}

impl Env {
    /// The engine's view of the version the shard runs on (`game_api::EngineReads`), noted when a log is attached.
    pub(crate) fn view(&self) -> View<'_, EngineReads> {
        match &self.read_log {
            Some(log) => View::noted(&self.content, log, crate::dispatch::ENGINE),
            None => View::new(&self.content),
        }
    }
}

/// What the shard owns and changes.
#[derive(Debug)]
pub(crate) struct State {
    pub(crate) now: GameTime,
    pub(crate) world: World,
    pub(crate) rng: Rng,
    pub(crate) timers: Timers<EngineTimer>,
    pub(crate) system_timers: Timers<Scheduled>,
    /// The timer changes of the call running now, kept or undone when it returns.
    pub(crate) timer_edits: TimerEdits,
    /// The versions systems pinned.
    pub(crate) pins: Pins,
    /// The reconcile work of the last commit.
    pub(crate) reconciling: Reconciling,
    /// Each player's next periodic save, cancelled when it leaves the world.
    pub(crate) save_timers: BTreeMap<PlayerKey, TimerKey>,
    /// Each player's next save of a held answer whose save failed (D141), cancelled when it is released or the player
    /// leaves.
    pub(crate) durable_retries: BTreeMap<PlayerKey, TimerKey>,
    /// Scratch: the players whose held answer waits for its save ([`world::World::take_holding`]).
    pub(crate) holding: Vec<PlayerKey>,
    /// Each warm map instance's wind-down timer: one per instance, cancelled when a player arrives or a newer one
    /// replaces it, so trips between empty maps leave no timers behind.
    pub(crate) wind_downs: BTreeMap<MapInstanceId, TimerKey>,
    pub(crate) queue: Queue,
    pub(crate) text: String,
    /// What finishes the answer of the command running now, once its requests ran ([`Ctx::answer_when_settled`]).
    pub(crate) settled: Option<game_api::SettledAnswer>,
    pub(crate) batch: PacketBatch,
    pub(crate) outbound: Vec<Outbound>,
    pub(crate) scratch_instances: Vec<MapInstanceId>,
    pub(crate) stats: ShardStats,
    pub(crate) next_tick: Option<GameTime>,
    /// The instance whose shared entity listing the running call sends once ([`game_api::Ctx::send_listing`]).
    pub(crate) listing: Option<MapInstanceId>,
    /// How deep fault recovery is: a fault while moving players to safety disconnects them instead.
    pub(crate) recovering: u8,
    pub(crate) stopped: bool,
    /// The recording that runs, if any (`docs/spec/toolkit/recorder.md`).
    pub(crate) recorder: Option<Box<Recorder>>,
    /// The number of the last joint save sent (D156).
    pub(crate) next_joint: u64,
    /// The player whose entry runs: its first map join is not reported to the realm as a map change, its entry report
    /// (which carries the map) follows the join.
    pub(crate) entering: Option<PlayerKey>,
}

/// The most timers one call of [`Shard::run_due_timers`] fires: a handler that keeps scheduling at zero delay cannot
/// hold the shard; the rest fire at the next step.
const TIMER_BUDGET: u32 = 4096;

/// One shard: its world, its timers and its generator, run on the systems of a [`Registry`].
///
/// A step, as the host runs it:
///
/// ```text
/// for each inbox message: shard.handle(message, now, queues)
/// shard.run_reconciles(now)      a commit's reconcile work, within its budget
/// shard.run_due_timers(now)
/// shard.tick_active_maps(now)
/// shard.flush_output(...)        bytes per session, to the connections' queues
/// shard.drain_outbound()         saves, disconnects, leaves, replies, faults
/// wait for the next message, at most until shard.next_deadline()
/// ```
///
/// Everything inside is a function of the messages, their order, `now` and the seed: two shards given the same
/// produce the same bytes.
#[derive(Debug)]
pub struct Shard {
    pub(crate) env: Env,
    pub(crate) state: State,
}

impl Shard {
    /// A shard with no players, at time zero.
    #[must_use]
    pub fn new(config: ShardConfig, content: Arc<Content>, registry: Arc<Registry>) -> Self {
        let rng = Rng::for_shard(config.seed, config.index);
        let mut world = World::new();
        world.set_wall_start(config.wall_start_us);
        Self {
            env: Env {
                config,
                content,
                registry,
                read_log: None,
            },
            state: State {
                now: GameTime::ZERO,
                world,
                rng,
                timers: Timers::new(),
                system_timers: Timers::new(),
                timer_edits: TimerEdits::new(),
                pins: Pins::new(),
                reconciling: Reconciling::default(),
                save_timers: BTreeMap::new(),
                durable_retries: BTreeMap::new(),
                holding: Vec::new(),
                wind_downs: BTreeMap::new(),
                queue: Queue::new(),
                text: String::new(),
                settled: None,
                batch: PacketBatch::new(),
                outbound: Vec::new(),
                scratch_instances: Vec::new(),
                stats: ShardStats::default(),
                // Armed when an instance becomes active ([`Shard::sync_tick`]).
                next_tick: None,
                listing: None,
                recovering: 0,
                stopped: false,
                recorder: None,
                next_joint: 0,
                entering: None,
            },
        }
    }

    /// Its configuration.
    #[must_use]
    pub const fn config(&self) -> &ShardConfig {
        &self.env.config
    }

    /// The content version it runs on.
    #[must_use]
    pub fn content(&self) -> &Content {
        &self.env.content
    }

    /// Its world, to inspect (commands, tests).
    #[must_use]
    pub const fn world(&self) -> &World {
        &self.state.world
    }

    /// Its counters.
    #[must_use]
    pub const fn stats(&self) -> ShardStats {
        self.state.stats
    }

    /// How many timers it has scheduled, the engine's and the systems' (metrics, and tests that nothing piles up).
    #[must_use]
    pub fn pending_timers(&self) -> usize {
        self.state.timers.len() + self.state.system_timers.len()
    }

    /// The time of its last step.
    #[must_use]
    pub const fn now(&self) -> GameTime {
        self.state.now
    }

    /// Whether it handled [`Inbound::Shutdown`].
    #[must_use]
    pub const fn is_stopped(&self) -> bool {
        self.state.stopped
    }

    /// Handles one inbox message at `now`; `queues` gives the lines of [`Inbound::Packets`].
    pub fn handle(&mut self, message: Inbound, now: GameTime, queues: &mut dyn PacketQueues) {
        if let Some(recorder) = &mut self.state.recorder {
            match &message {
                // A batch of lines is recorded once taken, with the lines.
                Inbound::Packets { .. } => {}
                // A commit is recorded as the files that changed, which a replay prepares again; a stopped shard
                // ignores it, so a replay must not take it either.
                Inbound::Commit(_) if self.state.stopped => {}
                Inbound::Commit(commit) => recorder.content(now, &self.env.content, &commit.content),
                _ => recorder.message(now, &message, Vec::new()),
            }
        }
        self.advance(now);
        if self.state.stopped && !matches!(message, Inbound::SaveDone { .. }) {
            // An operation reserved for a shard that stopped is never saved here: the realm releases it (D156).
            if let Inbound::Realm(realm::RealmAnswer::Reserved { op_id, .. }) = message {
                self.state.outbound.push(Outbound::Abandoned { op_id });
            }
            return;
        }
        match message {
            Inbound::Enter {
                session,
                account,
                role,
                character,
                save_floor,
                channel,
                region,
            } => self.enter(crate::sequence::Entering {
                session,
                account,
                role,
                character,
                save_floor,
                channel,
                codepage: region.codepage(),
            }),
            Inbound::Packets { session } => self.packets(session, now, queues),
            Inbound::Exit { session } => {
                if let Some(player) = self.state.world.player_by_session(session) {
                    self.exit(player);
                }
            }
            Inbound::Command { id, name, args, caller } => self.command(id, &name, &args, caller),
            Inbound::SaveDone {
                character,
                session,
                version,
                result,
            } => self.save_done(character, session, version, result),
            Inbound::Shutdown => self.shutdown(),
            Inbound::Commit(commit) => self.commit(commit),
            Inbound::ItemIds { runs } => self.state.world.item_ids_mut().grant(&runs),
            Inbound::DayChanged { day } => self.state.world.set_day(day),
            Inbound::ItemBlock { generation, vnums } => {
                self.state.world.item_block_mut().block(generation, vnums);
            }
            Inbound::ItemLift { generation } => {
                self.state.world.item_block_mut().lift(generation);
            }
            Inbound::Realm(answer) => self.realm_answer(answer),
        }
        self.settle();
        self.sync_tick();
    }

    /// Fires every timer due at `now`, engine and systems in deadline order (the engine's first on a tie). A stopped
    /// shard fires none.
    pub fn run_due_timers(&mut self, now: GameTime) {
        self.advance(now);
        if self.state.stopped {
            return;
        }
        if let Some(recorder) = &mut self.state.recorder {
            let due = |deadline: Option<GameTime>| deadline.is_some_and(|at| at <= now);
            if due(self.state.timers.next_deadline()) || due(self.state.system_timers.next_deadline()) {
                recorder.push(Event::Timers { at: now });
            }
        }
        for _ in 0..TIMER_BUDGET {
            let engine = self.state.timers.next_deadline().filter(|&at| at <= now);
            let system = self.state.system_timers.next_deadline().filter(|&at| at <= now);
            let engine_first = match (engine, system) {
                (Some(engine), Some(system)) => engine <= system,
                (Some(_), None) => true,
                (None, Some(_)) => false,
                (None, None) => return,
            };
            self.state.stats.timers += 1;
            if engine_first {
                if let Some((_, timer)) = self.state.timers.pop_due(now) {
                    self.engine_timer(timer);
                }
            } else if let Some((_, timer)) = self.state.system_timers.pop_due(now) {
                self.system_timer(timer);
            }
            self.settle();
            self.sync_tick();
        }
    }

    /// Keeps the map tick's deadline to the active instances (plan §6: a shard with none has nothing to tick, and
    /// nothing wakes it for a tick): armed at the next multiple of `tick_ms` when an instance is active and none is
    /// due, cleared when none is. Called at the end of every step that may activate or wind down an instance (a join,
    /// a leave, a channel move, a forced rejoin, a reload's redraw, a fault), so a recording's replay arms it at the
    /// same times.
    pub(crate) fn sync_tick(&mut self) {
        if self.state.world.active_instances().is_empty() || self.env.registry.ticks().is_empty() {
            self.state.next_tick = None;
        } else if self.state.next_tick.is_none() {
            let tick = u64::from(self.env.config.tick_ms.max(1));
            let now = self.state.now.as_millis();
            self.state.next_tick = Some(GameTime::from_millis(
                (now / tick).saturating_add(1).saturating_mul(tick),
            ));
        }
    }

    /// Ticks every active map instance once if a tick is due (only when a system has a tick handler). A shard that
    /// fell behind skips the ticks it missed rather than running them in a burst. A stopped shard does not tick.
    pub fn tick_active_maps(&mut self, now: GameTime) {
        self.advance(now);
        if self.state.stopped {
            return;
        }
        let Some(due) = self.state.next_tick else {
            return;
        };
        if due > now {
            return;
        }
        if let Some(recorder) = &mut self.state.recorder {
            recorder.push(Event::Ticks { at: now });
        }
        let tick = u64::from(self.env.config.tick_ms.max(1));
        let next = due.plus_millis(tick);
        self.state.next_tick = Some(if next <= now { now.plus_millis(tick) } else { next });

        // The instances active when the tick starts, in key order; each is checked again before every handler, since
        // a tick before may have emptied it (warm) or failed and dropped it.
        let mut active = core::mem::take(&mut self.state.scratch_instances);
        active.clear();
        active.extend_from_slice(self.state.world.active_instances());
        for &instance in &active {
            for index in 0..self.env.registry.ticks().len() {
                let Some(&handler) = self.env.registry.ticks().get(index) else {
                    break;
                };
                let still_active = self
                    .state
                    .world
                    .instance(instance)
                    .is_some_and(|map| map.lifecycle() == world::Lifecycle::Active);
                if !still_active {
                    break;
                }
                let scope = crate::dispatch::Scope::instance(handler.system, "tick", instance);
                let _ = self.call(scope, |ctx| (handler.function)(ctx, instance));
                self.settle();
            }
        }
        active.clear();
        self.state.scratch_instances = active;
        self.sync_tick();
    }

    /// When the shard next has something to do without a message: now while reconcile work waits, else the earliest
    /// timer or tick; never, once stopped.
    pub fn next_deadline(&mut self) -> Option<GameTime> {
        if self.state.stopped {
            return None;
        }
        if self.reconciles_pending() > 0 {
            return Some(self.state.now);
        }
        [
            self.state.timers.next_deadline(),
            self.state.system_timers.next_deadline(),
            self.state.next_tick,
        ]
        .into_iter()
        .flatten()
        .min()
    }

    /// Hands the output of the step to `sink`, session by session; a session that overflowed its buffer is also
    /// disconnected ([`Outbound::Disconnect`]). Call it before [`Shard::drain_outbound`].
    pub fn flush_output(&mut self, sink: &mut dyn FnMut(Flushed<'_>)) {
        let State {
            world,
            outbound,
            recorder,
            ..
        } = &mut self.state;
        // Every flush is a boundary of the recording, an empty one too: a replay that sends something where the
        // recorded shard sent nothing must differ there, not at a later flush (or never, after the last one).
        if let Some(recorder) = recorder {
            recorder.push(Event::Flush);
        }
        world.flush(&mut |flushed| {
            if flushed.overflowed {
                outbound.push(Outbound::Disconnect {
                    session: flushed.session,
                    reason: game_api::DisconnectReason::OutputOverflow,
                });
            }
            // While recording, each session's packets are read back as its client reads them, before the host has
            // them: the flushed bytes are whole packets, so nothing is kept between two flushes.
            if let Some(recorder) = recorder {
                recorder.output(flushed.session, flushed.codepage, flushed.bytes);
            }
            sink(flushed);
        });
    }

    /// What the host does after the step, in order. A shard that runs low on item numbers asks for a block here, once
    /// per step at most (D66).
    pub fn drain_outbound(&mut self) -> std::vec::Drain<'_, Outbound> {
        if !self.state.stopped && self.state.world.item_ids().wants_block() {
            self.state.world.item_ids_mut().requested();
            self.state.outbound.push(Outbound::ItemIds {
                count: world::items::ITEM_ID_BLOCK,
            });
        }
        // An instance that gave its last client ID refuses every further spawn (`entities.md` §1): the host logs it
        // once per instance. Nothing is dropped and nobody moved: the report only carries the message.
        let State { world, outbound, .. } = &mut self.state;
        for instance in world.take_exhausted_instances() {
            outbound.push(Outbound::Fault(FaultReport {
                system: ENGINE,
                during: "spawn",
                message: format!(
                    "{instance} gave its last client ID: it refuses every further monster, NPC and ground item"
                ),
                instance: None,
                players: 0,
            }));
        }
        let State { outbound, recorder, .. } = &mut self.state;
        // Every take is a boundary too, an empty one included (see the flush).
        if let Some(recorder) = recorder {
            recorder.push(Event::Take);
            for message in outbound.iter() {
                recorder.outbound(message);
            }
        }
        outbound.drain(..)
    }

    /// Starts a recording from the shard's state now (`docs/spec/toolkit/recorder.md`), its events kept in memory up
    /// to [`RECORDING_LIMIT`] bytes. Call it between two steps, after the host flushed the output and took the shard's
    /// messages.
    ///
    /// # Errors
    /// [`RecordError`] when a recording runs already or the state cannot be captured now.
    pub fn start_recording(&mut self) -> Result<(), RecordError> {
        self.start_recording_with_limit(RECORDING_LIMIT)
    }

    /// [`Shard::start_recording`] with another limit (tests of the limit).
    ///
    /// # Errors
    /// As [`Shard::start_recording`].
    pub fn start_recording_with_limit(&mut self, limit: usize) -> Result<(), RecordError> {
        if self.state.recorder.is_some() {
            return Err(RecordError::AlreadyRecording);
        }
        let snapshot = self.snapshot().map_err(RecordError::Snapshot)?;
        let header = RecordingHeader {
            content: ContentStamp::of(&self.env.content),
            shard: self.env.config.index,
            channels: self.env.config.channels.clone(),
            seed: self.env.config.seed,
            tick_ms: self.env.config.tick_ms,
            wall_start_us: self.env.config.wall_start_us,
        };
        self.state.recorder = Some(Box::new(Recorder::new(header, snapshot, limit)));
        Ok(())
    }

    /// Ends the recording that runs, if any, and hands it over.
    pub fn stop_recording(&mut self) -> Option<Recording> {
        self.state.recorder.take().map(|recorder| recorder.finish())
    }

    /// The bytes of memory the running recording's events take, which its limit bounds; `None` when none runs.
    #[must_use]
    pub fn recording_bytes(&self) -> Option<usize> {
        self.state.recorder.as_ref().map(|recorder| recorder.kept_bytes())
    }

    /// How many events the running recording holds; `None` when none runs.
    #[must_use]
    pub fn recording_len(&self) -> Option<usize> {
        self.state.recorder.as_ref().map(|recorder| recorder.len())
    }

    pub(crate) fn advance(&mut self, now: GameTime) {
        self.state.now = self.state.now.max(now);
    }

    fn engine_timer(&mut self, timer: EngineTimer) {
        match timer {
            EngineTimer::WindDown { instance, epoch } => {
                self.state.wind_downs.remove(&instance);
                self.state.world.wind_down(instance, epoch);
            }
            EngineTimer::Save { player } => {
                self.state.save_timers.remove(&player);
                if self.state.world.player(player).is_some() {
                    self.save(player);
                    self.schedule_periodic_save(player, false);
                }
            }
            EngineTimer::DurableRetry { player } => {
                self.state.durable_retries.remove(&player);
                self.save_held(player);
            }
        }
    }

    fn system_timer(&mut self, scheduled: Scheduled) {
        let Scheduled { system, timer } = scheduled;
        let scope = crate::dispatch::Scope {
            system,
            during: "timer",
            instance: timer.instance(&self.state.world),
        };
        let _ = self.call(scope, |ctx| (timer.handler)(ctx, timer.target, timer.data));
    }

    fn packets(&mut self, session: SessionId, now: GameTime, queues: &mut dyn PacketQueues) {
        let mut batch = core::mem::take(&mut self.state.batch);
        batch.clear();
        queues.take(session, &mut batch);
        if let Some(recorder) = &mut self.state.recorder {
            let lines = batch.lines().map(Box::from).collect();
            recorder.message(now, &Inbound::Packets { session }, lines);
        }
        if let Some(player) = self.state.world.player_by_session(session) {
            for line in batch.lines() {
                let line = dialog_answer(line);
                let Some(&entry) = self.env.registry.packet(game_api::header_of(line)) else {
                    self.state.stats.unknown_packets += 1;
                    continue;
                };
                self.state.stats.packets += 1;
                let instance = self.state.world.player(player).and_then(world::Player::instance);
                let scope = crate::dispatch::Scope {
                    system: entry.system,
                    during: "packet",
                    instance,
                };
                if let Ok(Err(_)) = self.call(scope, |ctx| (entry.handler)(ctx, player, line)) {
                    self.state.stats.refused_packets += 1;
                }
                self.settle();
            }
        }
        batch.clear();
        self.state.batch = batch;
    }

    fn command(&mut self, id: CommandId, name: &str, args: &str, caller: CommandCaller) {
        let result = self.run_command(name, args, caller);
        self.state.outbound.push(Outbound::Reply { id, result });
    }

    fn run_command(&mut self, name: &str, args: &str, caller: CommandCaller) -> Result<String, game_api::CommandError> {
        use game_api::{Caller, CommandCall, CommandError};
        let (system, spec) = self.env.registry.command(name).ok_or(CommandError::Unknown)?;
        let spec = *spec;
        // A command has no map instance (runtime.md §6, "Faults"): a panic loses its effect and nothing else, so one
        // player's failed command never drops the map everyone around it stands on.
        let (caller, role) = match caller {
            CommandCaller::Operator => (Caller::Operator, None),
            CommandCaller::OnBehalf(role) => (Caller::Operator, Some(role)),
            CommandCaller::Session(session) => {
                let player = self
                    .state
                    .world
                    .player_by_session(session)
                    .ok_or(CommandError::Forbidden)?;
                let found = self.state.world.player(player).ok_or(CommandError::Forbidden)?;
                if found.role() < spec.access.role {
                    return Err(CommandError::Forbidden);
                }
                (Caller::Player(player), Some(found.role()))
            }
        };
        let scope = crate::dispatch::Scope {
            system,
            during: "command",
            instance: None,
        };
        const FAILED: CommandError = CommandError::Refused("the command failed; the fault is logged");
        self.state.settled = None;
        let answer = self
            .call(scope, |ctx| (spec.handler)(ctx, CommandCall { caller, role, args }))
            .unwrap_or(Err(FAILED));
        // A handler that asked to finish its answer once its requests ran: they run now (with the events they raise),
        // then the answer reads the world as they left it (`docs/spec/world/runtime.md` §4).
        let Some(finish) = self.state.settled.take() else {
            return answer;
        };
        let interim = answer?;
        self.settle();
        self.call(scope, |ctx| finish(ctx, &interim)).unwrap_or(Err(FAILED))
    }

    /// The worker's answer to a save of `session`'s player. A stored version releases a held answer it covers (D141);
    /// a superseded one releases nothing (the newer snapshot holds the outcome too and is answered itself); a failure
    /// marks everything for the next save, and a held answer it covers is told once and sent again every
    /// [`crate::DURABLE_RETRY_MS`].
    fn save_done(
        &mut self,
        character: CharacterId,
        session: SessionId,
        version: u64,
        result: Result<Saved, SaveFailed>,
    ) {
        // It left (its final save is the host's to wait for), or another session holds the character now: an answer
        // about another session's save never touches this player.
        let Some(player) = self
            .state
            .world
            .player_by_character(character)
            .filter(|&key| self.state.world.player(key).is_some_and(|p| p.session() == session))
        else {
            return;
        };
        let Some(save) = self.state.world.save_state_mut(player) else {
            return;
        };
        save.answered = save.answered.max(version);
        let newest = version == save.sent;
        match result {
            Ok(Saved::Stored(stored)) => {
                save.confirmed = save.confirmed.max(version);
                save.version = save.version.max(stored);
                // The newest snapshot sent is stored (an older one stored may have been carried again by a newer
                // one): every event a snapshot carried is stored.
                if newest {
                    self.state.world.events_stored(player);
                }
                if self.state.world.release_held(player, version)
                    && let Some(timer) = self.state.durable_retries.remove(&player)
                {
                    self.state.timers.cancel(timer);
                }
            }
            Ok(Saved::Superseded) => {}
            // Saved again at the next save (the host's worker already retried), the events with it: the items are
            // marked changed too, so a save off a base map (which saves no position) still writes them.
            Err(SaveFailed) => {
                save.dirty = true;
                if let Some(saving) = self.state.world.player_mut(player) {
                    saving.items_mut().mark_changed();
                    saving.mark_progress_changed();
                }
                self.held_save_failed(player, version);
            }
        }
    }

    /// The realm's answer (D154): a delivery is written to the players it names, in their codepages; any other goes to
    /// the system registered for its kind, in the scope of its character's map instance. An answer for a character no
    /// longer here, or of a kind nobody handles, is dropped.
    ///
    /// An operation reserved ([`realm::RealmAnswer::Reserved`]) must be saved with its rows while its answer is handled
    /// ([`Outbound::SaveWith`]): when it is not (its character left, its handler gave up or faulted, nobody handles its
    /// kind), the realm is told it is abandoned ([`Outbound::Abandoned`]) so its reservation is released at once
    /// (D156, `docs/spec/realm/coordinator.md` §5).
    fn realm_answer(&mut self, answer: realm::RealmAnswer) {
        let realm::RealmAnswer::Reserved { op_id, .. } = answer else {
            self.dispatch_realm_answer(&answer);
            return;
        };
        let mark = self.state.outbound.len();
        self.dispatch_realm_answer(&answer);
        self.settle();
        let saved = self.state.outbound.get(mark..).is_some_and(|sent| {
            sent.iter()
                .any(|out| matches!(out, Outbound::SaveWith { op_id: id, .. } if *id == op_id))
        });
        if !saved {
            self.state.outbound.push(Outbound::Abandoned { op_id });
        }
    }

    fn dispatch_realm_answer(&mut self, answer: &realm::RealmAnswer) {
        use realm::{Deliver, RealmAnswer};
        use world::Audience;
        if let RealmAnswer::Deliver { to, text } = answer {
            let State { world, .. } = &mut self.state;
            let content = &self.env.content;
            match to {
                Deliver::All => world.broadcast(content, Audience::Shard, text),
                Deliver::AllExcept(except) => {
                    let audience = world
                        .player_by_character(*except)
                        .map_or(Audience::Shard, Audience::ShardExcept);
                    world.broadcast(content, audience, text);
                }
                Deliver::Channel(channel) => {
                    let keys: Vec<PlayerKey> = world
                        .players()
                        .filter(|(_, player)| player.channel() == *channel)
                        .map(|(key, _)| key)
                        .collect();
                    for key in keys {
                        world.send(key, text);
                    }
                }
                Deliver::Characters(characters) => {
                    for &character in characters {
                        if let Some(key) = world.player_by_character(character) {
                            world.send(key, text);
                        }
                    }
                }
            }
            return;
        }
        let Some(handler) = self.env.registry.realm_answer(answer.kind()) else {
            return;
        };
        let player = answer.character().and_then(|c| self.state.world.player_by_character(c));
        let instance = player.and_then(|key| self.state.world.player(key).and_then(world::Player::instance));
        let scope = crate::dispatch::Scope {
            system: handler.system,
            during: "realm answer",
            instance,
        };
        let _ = self.call(scope, |ctx| ctx.dispatch_realm_answer(answer));
    }

    fn shutdown(&mut self) {
        let players: Vec<PlayerKey> = self.state.world.players().map(|(key, _)| key).collect();
        for player in players {
            if let Some(session) = self.state.world.player(player).map(world::Player::session) {
                self.state.outbound.push(Outbound::Disconnect {
                    session,
                    reason: game_api::DisconnectReason::Shutdown,
                });
            }
            self.exit(player);
            self.settle();
        }
        self.state.stopped = true;
        self.drop_reconciles();
        self.state.outbound.push(Outbound::Stopped);
    }
}

/// The packet of a client line: a line whose first word starts with `#` is the answer to a dialog (`#preq^1`), read as
/// the packet after the `#` (`preq^1`, whose `^` separates fields as a space does). Any other line is itself, and so
/// is a `#` without a header right after it (`# preq`: the reference server finds no handler for an empty header).
///
/// Source: reference server, channel session (it drops the `#` of the header before it finds the handler, and reads
/// `^` as a space in every line); `docs/spec/world/packets.md` §0.
pub(crate) fn dialog_answer(line: &str) -> &str {
    match line.trim_start_matches([' ', '^']).strip_prefix('#') {
        Some(packet) if !packet.starts_with([' ', '^']) => packet,
        _ => line,
    }
}
