//! [`Runtime`]: starts the shard threads and the save worker, and stops them in order.

use crate::clock::Clock;
use crate::config::{ClockMode, RuntimeConfig};
use crate::content::ContentHost;
use crate::host::{ChangeRun, Envelope, ShardHost, ShardView};
use crate::hub::{Admission, Gate, Hub, ShardLink, ShardState};
use crate::item_ids::ItemIdBlocks;
use crate::realm_host::RealmLink;
use crate::saves::{AnswerSink, SaveWorker};
use content::Content;
use game_api::{CommandError, Registry};
use ids::{AccountId, ChannelId};
use lobby::WorldGate;
use persistence::{CharacterRepository, ItemRepository, Repositories};
use shard::{CommandCaller, Inbound, Shard, ShardConfig, assign_channels};
use std::collections::HashMap;
use std::fmt;
use std::net::SocketAddr;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::JoinHandle;
use tokio::sync::oneshot;
use tokio::time::Instant;
use world::GameTime;

/// The highest port `mz` can name: the client keeps it as a signed 16-bit number.
const MOVE_PORT_MAX: u16 = 32767;

/// The world's host: one thread per shard, the save worker, the clock (`docs/spec/world/saves.md`).
#[derive(Debug)]
pub struct Runtime {
    pub(crate) shared: Arc<Shared>,
    threads: Vec<JoinHandle<()>>,
    /// The realm's thread (`realm-0`, D153).
    realm: Option<JoinHandle<()>>,
    /// The realm's write-behind task: the stop waits for its queued rows (review R1-7).
    realm_writes: Option<crate::realm_host::WriteBehind>,
}

/// What the runtime shares with its commands (`crate::commands`), which outlive no runtime but run on the network
/// runtime's threads.
#[derive(Debug)]
pub(crate) struct Shared {
    pub(crate) hub: Arc<Hub>,
    pub(crate) clock: Arc<Clock>,
    /// Held while the clock is moved, frozen or resumed and the shards' wakes are queued: two changes at once queue
    /// their wakes in the same order on every shard.
    advancing: Mutex<()>,
    /// The content: the versions kept, the current one being what the shards run. Host commands read it at each use
    /// (`ReadAtUse`, plan §7).
    pub(crate) content: ContentHost,
    /// The systems the shards run: the dry run names the readers and reconcilers of each changed part.
    pub(crate) registry: Arc<Registry>,
    /// The characters: the dry run counts those saved on the maps a version removes.
    pub(crate) characters: Characters,
    /// The items: the dry run counts those saved of the item definitions a version removes (D67).
    pub(crate) items: Items,
    /// Where `realm.record.stop` writes the realm's recordings.
    pub(crate) recordings: std::path::PathBuf,
}

/// The characters' store, as the content service reads it.
pub(crate) struct Characters(pub(crate) Arc<dyn CharacterRepository>);

impl fmt::Debug for Characters {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Characters")
    }
}

/// The items' store, as the content service reads it.
pub(crate) struct Items(pub(crate) Arc<dyn ItemRepository>);

impl fmt::Debug for Items {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("Items")
    }
}

impl Shared {
    /// The content the world runs now.
    pub(crate) fn content(&self) -> Arc<Content> {
        self.content.current()
    }
}

/// The way to the content the world runs, for the server's commands (`content.status`): read at each use, never kept
/// (`ReadAtUse`, plan §7).
#[derive(Clone, Debug)]
pub struct ContentReader(Arc<Shared>);

impl ContentReader {
    /// The content the world runs now.
    #[must_use]
    pub fn current(&self) -> Arc<Content> {
        self.0.content()
    }

    /// A new character's starting items from the content the world runs now, with the hold that keeps a removal of
    /// their definitions waiting until it is stored (`content::starts`, PR #12 P3).
    pub(crate) fn starting_items(
        &self,
        class: ids::Class,
    ) -> Result<(Vec<persistence::NewItem>, crate::content::starts::StartHold), &'static str> {
        let shared = &self.0;
        shared
            .content
            .starts
            .hold(|| crate::fixture::starting_items(&shared.content(), class))
    }

    /// A new character's starting skills from the content the world runs now (`world.toml`'s `start.skills`, D89).
    pub(crate) fn starting_skills(&self, class: ids::Class) -> Vec<u16> {
        crate::fixture::starting_skills(&self.0.content(), class)
    }
}

/// The host's records of the sessions, for the server's commands (`fixture.apply`): read on the shard threads at each
/// use.
#[derive(Clone, Debug)]
pub struct SessionsReader(Arc<Shared>);

impl SessionsReader {
    /// Whether a shard holds a session of `account`: its character in the world, or leaving (out of the world, its
    /// final save not answered yet), which `players.list` no longer shows. A shard that is gone (poisoned, ended)
    /// holds none: it let every session go.
    ///
    /// # Errors
    /// [`RuntimeError::Busy`] when a shard has no room for the question.
    pub async fn holds_account(&self, account: AccountId) -> Result<bool, RuntimeError> {
        for shard in 0..self.0.hub.shards.len() {
            match self.0.hub.ask(shard, move |host| host.holds_account(account)).await {
                Ok(true) => return Ok(true),
                Ok(false) | Err(RuntimeError::ShardGone) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(false)
    }
}

impl Shared {
    /// Moves a frozen clock `ms` forward and sends the change to every shard, which runs what became due.
    ///
    /// # Errors
    /// [`RuntimeError::RealClock`] when the clock runs; [`RuntimeError::Busy`] when a shard has no room for the change
    /// (the clock did not move).
    pub(crate) fn advance_clock(&self, ms: u64) -> Result<ClockChanged, RuntimeError> {
        let _advancing = self.global_change();
        if self.clock.mode() != ClockMode::Manual {
            return Err(RuntimeError::RealClock);
        }
        self.admit_changes()?;
        let Some(now) = self.clock.advance(ms) else {
            self.release_changes(self.hub.shards.len());
            return Err(RuntimeError::RealClock);
        };
        Ok(self.send_changes(now))
    }

    /// Freezes the clock (`true`) or lets it run on (`false`) and sends the change to every shard.
    ///
    /// # Errors
    /// [`RuntimeError::Busy`] when a shard has no room for the change (the clock did not change).
    pub(crate) fn set_frozen(&self, frozen: bool) -> Result<ClockChanged, RuntimeError> {
        let _advancing = self.global_change();
        self.admit_changes()?;
        let now = if frozen {
            self.clock.freeze()
        } else {
            self.clock.resume()
        };
        Ok(self.send_changes(now))
    }

    /// The lock every global change takes while it is admitted and sent (clock changes and content commits): two
    /// changes at once reach every shard in the same order. Nothing panics or waits on I/O while holding it.
    pub(crate) fn global_change(&self) -> MutexGuard<'_, ()> {
        self.advancing.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Takes a place for a global change (a clock change, a commit) in the inbox of every shard whose thread still
    /// runs, or none (`docs/spec/world/saves.md` §2: a clock change is admitted like a command).
    pub(crate) fn admit_changes(&self) -> Result<(), RuntimeError> {
        for (index, link) in self.hub.shards.iter().enumerate() {
            if Self::woken(link) && !link.admit() {
                self.release_changes(index);
                return Err(RuntimeError::Busy);
            }
        }
        Ok(())
    }

    /// Gives back the places taken in the first `count` shards.
    pub(crate) fn release_changes(&self, count: usize) {
        for link in self.hub.shards.iter().take(count).filter(|link| Self::woken(link)) {
            link.release_place();
        }
    }

    /// An ended thread takes nothing more.
    pub(crate) fn woken(link: &ShardLink) -> bool {
        link.state() != ShardState::Ended
    }

    /// Sends the clock's new reading to every shard (the places were taken by [`Self::admit_changes`]), in the same
    /// order on every shard: the caller holds `advancing`.
    fn send_changes(&self, now: GameTime) -> ClockChanged {
        let reading = self.clock.reading();
        let mut done = Vec::with_capacity(self.hub.shards.len());
        for link in &self.hub.shards {
            if !Self::woken(link) {
                done.push(None);
                continue;
            }
            let (sender, receiver) = oneshot::channel();
            let change = Envelope::ClockChange {
                reading,
                done: Some(sender),
            };
            if link.inbox.send(change).is_err() {
                link.release_place();
                done.push(None);
            } else {
                done.push(Some(receiver));
            }
        }
        ClockChanged { now, done }
    }
}

/// A clock change sent to the shards: the clock's time after it, and each shard's completion.
#[derive(Debug)]
pub(crate) struct ClockChanged {
    pub(crate) now: GameTime,
    /// Per shard, answered once it took the change, ran what became due and flushed (or gave up on work that stays
    /// due); `None` when its thread ended.
    done: Vec<Option<oneshot::Receiver<ChangeRun>>>,
}

impl ClockChanged {
    /// Waits until every shard took the change, ran everything due by its time and flushed its output; returns the
    /// clock's time after the change.
    ///
    /// # Errors
    /// [`RuntimeError::ShardGone`] when a shard ended or was poisoned before it ran the change;
    /// [`RuntimeError::Unsettled`] when a shard ran it but work stayed due after its batches (council L5). The clock
    /// changed all the same, and the other shards ran it.
    pub(crate) async fn settled(self) -> Result<GameTime, RuntimeError> {
        let (mut gone, mut unsettled) = (false, false);
        for done in self.done {
            match done {
                Some(done) => match done.await {
                    Ok(ChangeRun::Settled) => {}
                    Ok(ChangeRun::Unsettled) => unsettled = true,
                    Err(_) => gone = true,
                },
                None => gone = true,
            }
        }
        if gone {
            Err(RuntimeError::ShardGone)
        } else if unsettled {
            Err(RuntimeError::Unsettled)
        } else {
            Ok(self.now)
        }
    }
}

/// The runtime could not do what was asked.
#[derive(Debug)]
pub enum RuntimeError {
    /// No shard owns the channel.
    NoSuchChannel(ChannelId),
    /// The shard stopped or failed and answers nothing more.
    ShardGone,
    /// The shard's inbox holds as many commands, inspections, entries and clock wakes as it admits: try again later.
    Busy,
    /// The clock is real: only a manual clock is advanced.
    RealClock,
    /// A shard took a clock change, but work was still due after the batches it runs for one (a timer that keeps
    /// scheduling itself at no delay, a bug): the change did not settle there.
    Unsettled,
    /// The operating system did not start a shard thread.
    Spawn(std::io::Error),
    /// The families could not be read from the store at the start (R1-19): the world does not start without them.
    Families(String),
    /// The bazaar's listings could not be read from the store at the start (D167, task 8.8 Q9): the world does not
    /// start without them.
    Bazaar(String),
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchChannel(channel) => write!(f, "no shard owns channel {channel}"),
            Self::ShardGone => f.write_str("the shard is gone"),
            Self::Busy => f.write_str("the shard is busy"),
            Self::RealClock => f.write_str("the clock is real and cannot be advanced"),
            Self::Unsettled => f.write_str("a shard did not settle after the clock change: work is still due"),
            Self::Spawn(error) => write!(f, "starting a shard thread: {error}"),
            Self::Families(error) => write!(f, "reading the families: {error}"),
            Self::Bazaar(error) => write!(f, "reading the bazaar listings: {error}"),
        }
    }
}

impl std::error::Error for RuntimeError {}

/// How the stop went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopped {
    /// Shards that did not confirm the stop (every character out, final saves handed over) by the deadline.
    pub shards_late: usize,
    /// Whether every save was written (or given up) by the deadline.
    pub saves_drained: bool,
    /// Shard threads that had not ended by the deadline, or by the end of the recordings' wait when there was one
    /// (left running; the process ends anyway).
    pub threads_stuck: usize,
    /// Recordings not written when the stop ended: one still running or being written after the recordings' wait
    /// ([`RECORDING_BUDGET`]), or one whose last write failed. Each is lost.
    pub recordings_unfinished: usize,
    /// Realm rows (relations) still queued in the realm's write-behind when the deadline came: lost (0 when it
    /// drained).
    pub realm_writes_unfinished: usize,
}

/// How long the stop waits, after the world's deadline, for shards with recording work left (a recording running, or
/// a stopped one being written): twice what a shard thread's end gives a write that runs, so its own last try fits.
pub const RECORDING_BUDGET: std::time::Duration = crate::host::LAST_WRITE_WAIT.saturating_mul(2);

/// How often the recordings' wait looks again.
const RECORDING_POLL: std::time::Duration = std::time::Duration::from_millis(20);

impl Runtime {
    /// Reads the families and the bazaar's listings from the store (D163, D167: the realm decides on nothing older),
    /// then starts one thread per shard, the realm's thread, the save worker on `tokio`, and the clock, with the
    /// systems of `registry` on `content`, saving to `repos`. Awaited on any runtime: nothing blocks a thread `tokio`
    /// needs while they are read.
    ///
    /// # Errors
    /// [`RuntimeError::Families`] when the families cannot be read (a world started without them would number new
    /// families over stored ones and lose every member: review R1-19); [`RuntimeError::Bazaar`] when the listings
    /// cannot be read (a bazaar started empty hides every stored listing from buyers and sellers: task 8.8 Q9);
    /// [`RuntimeError::Spawn`] when a thread cannot be started.
    pub async fn start(
        config: &RuntimeConfig,
        content: Arc<Content>,
        registry: Arc<Registry>,
        repos: &Repositories,
        tokio: tokio::runtime::Handle,
    ) -> Result<Self, RuntimeError> {
        Self::start_with_writer(config, content, registry, repos, tokio, crate::record::write).await
    }

    /// [`Runtime::start`] with another way to write recordings (tests of slow writes).
    pub(crate) async fn start_with_writer(
        config: &RuntimeConfig,
        content: Arc<Content>,
        registry: Arc<Registry>,
        repos: &Repositories,
        tokio: tokio::runtime::Handle,
        writer: crate::record::Writer,
    ) -> Result<Self, RuntimeError> {
        let families = crate::realm_host::load_families(&*repos.realm).await?;
        let listings = crate::realm_host::load_listings(&*repos.realm, &content).await?;
        let assigned = assign_channels(&config.channels, config.shards);
        let mut inboxes = Vec::with_capacity(assigned.len());
        let mut senders = Vec::with_capacity(assigned.len());
        let mut shard_of = HashMap::new();
        for (index, channels) in assigned.iter().enumerate() {
            for &channel in channels {
                shard_of.insert(channel, index);
            }
            let (sender, inbox) = mpsc::channel();
            senders.push(sender);
            inboxes.push(inbox);
        }
        let answers = senders.clone();
        let sink: AnswerSink = Arc::new(move |answer| {
            if let Some(inbox) = answers.get(answer.shard) {
                let _ = inbox.send(Envelope::Saved(answer));
            }
        });
        let (realm_sender, realm_inbox) = mpsc::channel();
        let realm_link = Arc::new(RealmLink::new(realm_sender, config.inbox_limit.max(1)));
        let to_realm = Arc::clone(&realm_link);
        let saves = SaveWorker::new(Arc::clone(&repos.characters), config.saves, tokio.clone(), sink)
            .with_realm(Arc::new(move |op, result| to_realm.write_done(op, result)));
        let links = senders
            .into_iter()
            .map(|sender| ShardLink::new(sender, config.inbox_limit.max(1)))
            .collect();
        let hub = Arc::new(Hub::new(links, shard_of, saves, realm_link));
        let item_ids = ItemIdBlocks::new(Arc::clone(&repos.items), tokio.clone(), Arc::clone(&hub));
        let clock = Arc::new(Clock::new(config.clock));
        let shared = Arc::new(Shared {
            hub: Arc::clone(&hub),
            clock: Arc::clone(&clock),
            advancing: Mutex::new(()),
            content: ContentHost::new(Arc::clone(&content), config.content.clone()),
            registry: Arc::clone(&registry),
            characters: Characters(Arc::clone(&repos.characters)),
            items: Items(Arc::clone(&repos.items)),
            recordings: config.recordings.clone(),
        });

        let (realm, realm_writes) = crate::realm_host::start(
            realm_inbox,
            Arc::clone(&hub),
            Arc::clone(&clock),
            Arc::clone(&repos.realm),
            families,
            listings,
            &tokio,
        )?;
        let mut threads = Vec::with_capacity(assigned.len());
        for ((index, channels), inbox) in assigned.into_iter().enumerate().zip(inboxes) {
            let shard_config = ShardConfig {
                index: u16::try_from(index).unwrap_or(u16::MAX),
                channels,
                seed: config.seed,
                tick_ms: config.tick_ms,
                wall_start_us: clock.wall_start(),
            };
            let shard = Shard::new(shard_config, Arc::clone(&content), Arc::clone(&registry));
            let host = ShardHost::new(index, shard, inbox, Arc::clone(&clock), Arc::clone(&hub))
                .with_recordings(config.recordings.clone())
                .with_writer(writer)
                .with_item_ids(item_ids.clone())
                .with_day(config.day);
            let spawned = std::thread::Builder::new()
                .name(format!("shard-{index}"))
                .spawn(move || host.run());
            match spawned {
                Ok(thread) => threads.push(thread),
                Err(error) => {
                    // The threads already started hold the hub that holds their inboxes: end them.
                    hub.begin_stop();
                    for shard in 0..hub.shards.len() {
                        let _ = hub.send(shard, Envelope::Halt);
                    }
                    hub.realm.halt();
                    return Err(RuntimeError::Spawn(error));
                }
            }
        }
        // Each shard's first block of item numbers (D66); it asks for the next one itself.
        for shard in 0..threads.len() {
            item_ids.reserve(shard, world::items::ITEM_ID_BLOCK);
        }
        tracing::info!(shards = threads.len(), seed = config.seed, clock = ?config.clock, "world started");
        crate::content::start_watcher(&shared, &tokio);
        Ok(Self {
            shared,
            threads,
            realm: Some(realm),
            realm_writes: Some(realm_writes),
        })
    }

    /// Tells the world where each channel takes clients (the lobby's public address and bound port of each), for the
    /// `mz` of a channel move (`docs/spec/world/channels.md` §2). Call it once the lobby listens. A move to a channel
    /// with no address published, or one that is not IPv4, is refused. A port above `32767` is published with a
    /// warning: the real client reads the port as a signed 16-bit number (`packets::channel::ChannelMove`) and cannot
    /// reach it, so a server for it configures lower ports (tests bind free ports and use their own client).
    pub fn publish_channels(&self, channels: impl IntoIterator<Item = (ChannelId, SocketAddr)>) {
        for (channel, address) in channels {
            let SocketAddr::V4(address) = address else {
                tracing::warn!(%channel, %address, "the channel's address is not IPv4: moves there are refused");
                continue;
            };
            if address.port() > MOVE_PORT_MAX {
                tracing::warn!(%channel, %address,
                    "the channel's port is above 32767: the client cannot follow a channel move there");
            }
            self.shared.hub.publish(channel, address);
        }
    }

    /// The lobby's way into the world.
    #[must_use]
    pub fn gate(&self) -> Arc<dyn WorldGate> {
        Arc::new(Gate(Arc::clone(&self.shared.hub), self.content()))
    }

    /// The clock's time now.
    #[must_use]
    pub fn now(&self) -> GameTime {
        self.shared.clock.now()
    }

    /// Moves a frozen clock `ms` forward and sends the change to every shard, which runs what became due when it
    /// takes it (after what is queued ahead of it); returns the new time without waiting for the shards. Advances from
    /// several threads are serialized with their changes, so every shard sees them in the order of their times.
    ///
    /// A clock change counts against a shard's inbox bound like a command: while a shard is stalled, advances fill its
    /// place and are then refused, before the clock moves, so a caller cannot queue changes without bound.
    ///
    /// # Errors
    /// [`RuntimeError::RealClock`] when the clock runs; [`RuntimeError::Busy`] when a running shard has no room (the
    /// clock did not move).
    pub fn advance_clock(&self, ms: u64) -> Result<GameTime, RuntimeError> {
        self.shared.advance_clock(ms).map(|changed| changed.now)
    }

    /// The clock's mode now (manual while frozen).
    #[must_use]
    pub fn clock_mode(&self) -> ClockMode {
        self.shared.clock.mode()
    }

    /// The way to the content the world runs, read at each use.
    #[must_use]
    pub fn content(&self) -> ContentReader {
        ContentReader(Arc::clone(&self.shared))
    }

    /// The host's records of the sessions, read at each use.
    #[must_use]
    pub fn sessions(&self) -> SessionsReader {
        SessionsReader(Arc::clone(&self.shared))
    }

    /// The way to the shards for the command front ends (`control`).
    #[must_use]
    pub fn dispatch(&self) -> Arc<dyn control::Dispatch> {
        Arc::clone(&self.shared) as Arc<dyn control::Dispatch>
    }

    /// Adds the host's commands (sessions, packets, the clock, maps: `docs/spec/toolkit/commands.md`; step times
    /// and memory: `docs/spec/toolkit/budgets.md`; the content: `docs/spec/content/reload.md` §6, §8).
    pub fn register_commands(&self, commands: &mut control::CommandsBuilder) {
        crate::commands::register_host(&self.shared, commands);
        crate::commands::register_metrics(&self.shared, commands);
        crate::commands::register_record(&self.shared, commands);
        crate::commands::register_economy(&self.shared, commands);
        crate::content::register_content(&self.shared, commands);
    }

    /// From now on, hands every `$` line of a player to the returned queue, for the in-game front end
    /// (`control::game::serve_game_lines`). Until a front end takes them, a `$` line is answered that commands are not
    /// available. [`Runtime::shutdown`] lets the queue go, and so does dropping the runtime.
    #[must_use]
    pub fn game_commands(&self) -> tokio::sync::mpsc::Receiver<control::game::GameCommand> {
        let (sender, receiver) = tokio::sync::mpsc::channel(control::game::GAME_QUEUE);
        self.shared.hub.set_game_commands(sender);
        receiver
    }

    /// What the shard of `channel` holds.
    ///
    /// # Errors
    /// [`RuntimeError::NoSuchChannel`], [`RuntimeError::ShardGone`], [`RuntimeError::Busy`].
    pub async fn inspect(&self, channel: ChannelId) -> Result<ShardView, RuntimeError> {
        let shard = self
            .shared
            .hub
            .shard_of(channel)
            .ok_or(RuntimeError::NoSuchChannel(channel))?;
        let (reply, answer) = oneshot::channel();
        self.shared
            .hub
            .send_admitted(shard, Envelope::Inspect(reply))
            .map_err(admission_error)?;
        answer.await.map_err(|_| RuntimeError::ShardGone)
    }

    /// Runs a command on the shard of `channel` (the front ends of task 2.10 call this).
    ///
    /// # Errors
    /// [`RuntimeError::NoSuchChannel`], [`RuntimeError::ShardGone`], [`RuntimeError::Busy`]; the command's own error
    /// inside.
    pub async fn command(
        &self,
        channel: ChannelId,
        name: &str,
        args: &str,
        caller: CommandCaller,
    ) -> Result<Result<String, CommandError>, RuntimeError> {
        let shard = self
            .shared
            .hub
            .shard_of(channel)
            .ok_or(RuntimeError::NoSuchChannel(channel))?;
        let (reply, answer) = oneshot::channel();
        let envelope = Envelope::Command {
            name: name.into(),
            args: args.into(),
            caller,
            line: None,
            reply,
        };
        self.shared
            .hub
            .send_admitted(shard, envelope)
            .map_err(admission_error)?;
        answer.await.map_err(|_| RuntimeError::ShardGone)
    }

    /// Whether no save is being written or waits.
    #[must_use]
    pub fn saves_idle(&self) -> bool {
        self.shared.hub.saves.is_idle()
    }

    /// Stops the world by `deadline` (`docs/spec/connection/sessions.md` §7): every shard lets its characters go with
    /// a final save, the save worker writes what it holds, then the shard threads end. Call it after the lobby
    /// stopped (its connections' exits are then already in the shards' inboxes) and before the database closes.
    ///
    /// Recordings have a phase of their own (`docs/spec/toolkit/recorder.md` §5): after `deadline`, the stop waits up
    /// to [`RECORDING_BUDGET`] more for the shards that still have one running or being written, so it may end after
    /// `deadline`; [`Stopped::recordings_unfinished`] counts those it lost.
    pub async fn shutdown(self, deadline: Instant) -> Stopped {
        self.shutdown_within(deadline, RECORDING_BUDGET).await
    }

    /// [`Runtime::shutdown`] with another recordings' budget (tests).
    pub(crate) async fn shutdown_within(mut self, deadline: Instant, recording_budget: std::time::Duration) -> Stopped {
        // No `$` line goes to the front end any more; its task ends once its queue is drained, which breaks the cycle
        // through the hub (the queue's sender) and the front end (the commands that hold the runtime). No shard holds
        // its inbox back for due work: the stop is in it. The content watcher asks for no more reloads, and a commit
        // is refused from now on.
        //
        // The stop and its messages go under the global-change lock a commit is admitted and sent under: a commit
        // either reached every shard before the stop, or sees the stop and is refused (none reaches a shard after
        // its stop, which would ignore it while the host runs it).
        {
            let _changing = self.shared.global_change();
            self.shared.hub.begin_stop();
            for shard in 0..self.shared.hub.shards.len() {
                let _ = self.shared.hub.send(shard, Envelope::Message(Inbound::Shutdown));
            }
        }
        self.shared.content.stop_watcher();
        let shards_late = self.wait_for_shards(ShardState::Stopped, deadline).await;
        let saves_drained = self.shared.hub.saves.drained(deadline).await;
        for shard in 0..self.shared.hub.shards.len() {
            let _ = self.shared.hub.send(shard, Envelope::Halt);
        }
        // The realm last: the shards' leaves and the saves' answers are in its inbox before its stop.
        self.shared.hub.realm.halt();
        if let Some(realm) = self.realm.take() {
            let until = Instant::now() + std::time::Duration::from_secs(1);
            while !realm.is_finished() && Instant::now() < until {
                tokio::time::sleep(RECORDING_POLL).await;
            }
            if realm.is_finished() {
                let _ = realm.join();
            }
        }
        // Its thread ended and dropped its end of the write-behind queue: the rows queued before are written now, by
        // the deadline, before the store closes.
        let realm_writes_unfinished = match self.realm_writes.take() {
            Some(writes) => writes.drained(deadline).await,
            None => 0,
        };
        if realm_writes_unfinished > 0 {
            tracing::error!(
                rows = realm_writes_unfinished,
                "realm rows were still queued at the deadline: lost"
            );
        }
        let mut threads_stuck = self.wait_for_shards(ShardState::Ended, deadline).await;
        // Whether a shard has recording work left is read from its slot, not from where its thread is: a shard that
        // has not reached its end yet (the deadline came first) still has its running recording to write.
        let pending = self.recordings_pending();
        if pending > 0 {
            tracing::warn!(
                shards = pending,
                budget_s = recording_budget.as_secs(),
                "waiting for recordings to be written"
            );
            let until = Instant::now() + recording_budget;
            while self.recordings_pending() > 0 && Instant::now() < until {
                tokio::time::sleep_until(until.min(Instant::now() + RECORDING_POLL)).await;
            }
            threads_stuck = self.behind(ShardState::Ended);
        }
        for thread in std::mem::take(&mut self.threads) {
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
        // A commit admitted before the stop settles and logs its line in a task of its own (its caller may have been
        // cancelled): it is waited for, at most the settling's wait (the shards ended, so it ends at once), before
        // the change log's last lines reach its file (its writer never holds a reload; here it gets a moment).
        let settling = Instant::now() + self.shared.content.config.waits.settle;
        if !self.shared.content.service.idle(settling).await {
            tracing::warn!("a content change still runs at the stop: its line may miss the change log");
        }
        let shared = Arc::clone(&self.shared);
        let _ = tokio::task::spawn_blocking(move || shared.content.log.flush(LOG_FLUSH)).await;
        let recordings_unfinished = self
            .shared
            .hub
            .shards
            .iter()
            .map(|link| {
                let left = link.recording.unfinished();
                usize::from(left.pending) + left.lost
            })
            .sum();
        let stopped = Stopped {
            shards_late,
            saves_drained,
            threads_stuck,
            recordings_unfinished,
            realm_writes_unfinished,
        };
        if recordings_unfinished > 0 {
            tracing::error!(?stopped, "world stopped; recordings were lost");
        } else {
            tracing::info!(?stopped, "world stopped");
        }
        stopped
    }

    /// How many shards have recording work left (one running, or one being written).
    fn recordings_pending(&self) -> usize {
        self.shared
            .hub
            .shards
            .iter()
            .filter(|link| link.recording.unfinished().pending)
            .count()
    }

    /// How many shards have not reached `state`.
    fn behind(&self, state: ShardState) -> usize {
        self.shared
            .hub
            .shards
            .iter()
            .filter(|link| link.state() < state)
            .count()
    }

    /// Waits until every shard reached `state` (a poisoned shard counts as stopped), at most until `deadline`;
    /// returns how many did not.
    async fn wait_for_shards(&self, state: ShardState, deadline: Instant) -> usize {
        loop {
            let notified = self.shared.hub.changed.notified();
            let mut notified = std::pin::pin!(notified);
            notified.as_mut().enable();
            let behind = self
                .shared
                .hub
                .shards
                .iter()
                .filter(|link| link.state() < state)
                .count();
            if behind == 0 {
                return 0;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return self
                    .shared
                    .hub
                    .shards
                    .iter()
                    .filter(|link| link.state() < state)
                    .count();
            }
        }
    }
}

/// The error of a message from the outside that the shard did not take.
fn admission_error(refused: Admission) -> RuntimeError {
    match refused {
        Admission::Full => RuntimeError::Busy,
        Admission::Gone => RuntimeError::ShardGone,
    }
}

/// How long the stop waits for the change log's last lines to be written.
const LOG_FLUSH: std::time::Duration = std::time::Duration::from_secs(2);

impl Drop for Runtime {
    /// A runtime dropped without [`Runtime::shutdown`] (a test that ends early, an embedder) still ends its threads:
    /// they hold the hub that holds their inboxes, so they would otherwise wait for ever. It lets the `$` lines' queue
    /// go too: the front end's task waiting on it holds the hub through its commands, which holds the queue's sender
    /// (council J8), so on a tokio runtime that stays up it would otherwise wait for ever as well.
    fn drop(&mut self) {
        {
            let _changing = self.shared.global_change();
            self.shared.hub.begin_stop();
        }
        self.shared.content.stop_watcher();
        for shard in 0..self.shared.hub.shards.len() {
            let _ = self.shared.hub.send(shard, Envelope::Halt);
        }
        self.shared.hub.realm.halt();
    }
}
