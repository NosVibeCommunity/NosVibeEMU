//! [`Hub`]: what the lobby's threads, the shard threads and the save worker share: the shards' inboxes and states,
//! which shard owns each channel, and which session holds each character. It is the lobby's [`WorldGate`].

use crate::convert;
use crate::host::{Entering, Envelope, ShardHost};
use crate::record::RecordingSlot;
use crate::runtime::RuntimeError;
use crate::saves::SaveWorker;
use control::GameAnswer;
use control::game::GameCommand;
use ids::{ChannelId, CharacterId};
use lobby::{ExitCompletion, LinkId, WorldEntry, WorldExit, WorldGate, WorldLink, WorldRefused};
use shard::Inbound;
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Wake, Waker};
use tokio::sync::{Notify, mpsc, oneshot};
use world::SessionId;

/// Where a shard thread is in its life.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[repr(u8)]
pub(crate) enum ShardState {
    /// It takes characters.
    Running = 0,
    /// It handled the stop: every character left and their final saves went to the worker.
    Stopped = 1,
    /// Its core panicked; it refuses characters.
    Poisoned = 2,
    /// The thread ended.
    Ended = 3,
}

/// A shard thread, as the others reach it.
#[derive(Debug)]
pub(crate) struct ShardLink {
    pub(crate) inbox: Sender<Envelope>,
    state: AtomicU8,
    /// Messages from the outside (entries, commands, inspections) in the inbox and not yet taken by the thread.
    admitted: AtomicUsize,
    /// The most of them the inbox holds at once.
    limit: usize,
    /// Its recordings on their way to a file, shared with the thread: the runtime's stop waits for them.
    pub(crate) recording: Arc<RecordingSlot>,
}

impl ShardLink {
    pub(crate) fn new(inbox: Sender<Envelope>, limit: usize) -> Self {
        Self {
            inbox,
            state: AtomicU8::new(ShardState::Running as u8),
            admitted: AtomicUsize::new(0),
            limit,
            recording: Arc::default(),
        }
    }

    /// Takes a place in the inbox for a message from the outside; `false` when the inbox is full.
    pub(crate) fn admit(&self) -> bool {
        self.admitted
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                (n < self.limit).then_some(n + 1)
            })
            .is_ok()
    }

    /// Gives a place back: the thread took the message (or it was never sent).
    pub(crate) fn release_place(&self) {
        let _ = self
            .admitted
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1));
    }

    pub(crate) fn state(&self) -> ShardState {
        match self.state.load(Ordering::Acquire) {
            0 => ShardState::Running,
            1 => ShardState::Stopped,
            2 => ShardState::Poisoned,
            _ => ShardState::Ended,
        }
    }
}

/// The session that holds a character in the world, and its shard.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Presence {
    session: SessionId,
    shard: usize,
}

/// See the module documentation.
#[derive(Debug)]
pub(crate) struct Hub {
    pub(crate) shards: Vec<ShardLink>,
    shard_of: HashMap<ChannelId, usize>,
    presences: Mutex<HashMap<CharacterId, Presence>>,
    pub(crate) saves: SaveWorker,
    next_session: AtomicU64,
    /// Woken when a shard's state changes.
    pub(crate) changed: Notify,
    /// Where `$` lines go: the in-game command front end, once one is there ([`crate::Runtime::game_commands`]).
    game_commands: Mutex<Option<mpsc::Sender<GameCommand>>>,
    /// The runtime stops (or is dropped): a shard running a clock change's due work goes back to its inbox, where the
    /// stop waits.
    stopping: AtomicBool,
}

impl Hub {
    pub(crate) fn new(shards: Vec<ShardLink>, shard_of: HashMap<ChannelId, usize>, saves: SaveWorker) -> Self {
        Self {
            shards,
            shard_of,
            presences: Mutex::new(HashMap::new()),
            saves,
            next_session: AtomicU64::new(1),
            changed: Notify::new(),
            game_commands: Mutex::new(None),
            stopping: AtomicBool::new(false),
        }
    }

    /// The runtime stops: from now on no shard holds its inbox back for due work ([`Hub::stopping`]), and no `$` line
    /// goes to the front end any more (its queue, and the front end's task waiting on it, which holds the runtime
    /// through its commands, are let go).
    pub(crate) fn begin_stop(&self) {
        self.stopping.store(true, Ordering::Release);
        self.clear_game_commands();
    }

    /// Whether the runtime stops.
    pub(crate) fn stopping(&self) -> bool {
        self.stopping.load(Ordering::Acquire)
    }

    /// Sends the `$` lines from now on to `sender` (the in-game front end).
    pub(crate) fn set_game_commands(&self, sender: mpsc::Sender<GameCommand>) {
        *self.game_commands.lock().unwrap_or_else(PoisonError::into_inner) = Some(sender);
    }

    /// Stops sending `$` lines to the front end: its queue (and the front end's task waiting on it, which holds the
    /// runtime through its commands) is let go.
    fn clear_game_commands(&self) {
        *self.game_commands.lock().unwrap_or_else(PoisonError::into_inner) = None;
    }

    /// Hands a `$` line to the in-game front end.
    ///
    /// # Errors
    /// The answer for the player, and the line back, when there is no front end or it holds as many lines as it takes.
    pub(crate) fn hand_over_command(&self, command: GameCommand) -> Result<(), (GameAnswer, GameCommand)> {
        let unavailable = || GameAnswer::Failed("commands are not available on this server".into());
        let sender = self
            .game_commands
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .clone();
        let Some(sender) = sender else {
            return Err((unavailable(), command));
        };
        sender.try_send(command).map_err(|error| match error {
            mpsc::error::TrySendError::Full(command) => (
                GameAnswer::Failed("too many commands at once; try again".into()),
                command,
            ),
            mpsc::error::TrySendError::Closed(command) => (unavailable(), command),
        })
    }

    /// Runs `task` on the thread of `shard`, between two of its messages, and returns what it returns. Admitted like
    /// a command (`docs/spec/world/saves.md` §2).
    ///
    /// # Errors
    /// [`RuntimeError::Busy`] or [`RuntimeError::ShardGone`].
    pub(crate) async fn ask<T: Send + 'static>(
        &self,
        shard: usize,
        task: impl FnOnce(&mut ShardHost) -> T + Send + 'static,
    ) -> Result<T, RuntimeError> {
        self.ask_when(shard, Answer::AtOnce, task).await
    }

    /// Runs `task` on the thread of `shard` as [`Hub::ask`] does, and answers `when` says: at once, or after the flush
    /// of the step it ran in, for a task whose effect (an injected line handled) must be in the connections' queues
    /// before the answer leaves (`docs/spec/toolkit/commands.md` §3).
    ///
    /// # Errors
    /// [`RuntimeError::Busy`] or [`RuntimeError::ShardGone`] (also when the shard was poisoned before the flush).
    pub(crate) async fn ask_when<T: Send + 'static>(
        &self,
        shard: usize,
        when: Answer,
        task: impl FnOnce(&mut ShardHost) -> T + Send + 'static,
    ) -> Result<T, RuntimeError> {
        let (reply, answer) = oneshot::channel();
        let task = Box::new(move |host: &mut ShardHost| {
            let value = task(host);
            match when {
                Answer::AtOnce => {
                    let _ = reply.send(value);
                }
                Answer::AfterFlush => host.after_flush(Box::new(move || {
                    let _ = reply.send(value);
                })),
            }
        });
        self.send_admitted(shard, Envelope::Task(task))
            .map_err(|refused| match refused {
                Admission::Full => RuntimeError::Busy,
                Admission::Gone => RuntimeError::ShardGone,
            })?;
        answer.await.map_err(|_| RuntimeError::ShardGone)
    }

    pub(crate) fn shard_of(&self, channel: ChannelId) -> Option<usize> {
        self.shard_of.get(&channel).copied()
    }

    pub(crate) fn set_state(&self, shard: usize, state: ShardState) {
        if let Some(link) = self.shards.get(shard) {
            // States only move forward.
            link.state.fetch_max(state as u8, Ordering::AcqRel);
            self.changed.notify_waiters();
        }
    }

    /// Sends a message the inbox always takes (exits, save answers, wakes, the stop): each is bounded by the sessions
    /// and saves that exist, not by the outside.
    pub(crate) fn send(&self, shard: usize, envelope: Envelope) -> Result<(), Envelope> {
        match self.shards.get(shard) {
            Some(link) => link.inbox.send(envelope).map_err(|error| error.0),
            None => Err(envelope),
        }
    }

    /// Sends a message from the outside (an entry, a command, an inspection) if the shard's inbox has room for it.
    pub(crate) fn send_admitted(&self, shard: usize, envelope: Envelope) -> Result<(), Admission> {
        let Some(link) = self.shards.get(shard) else {
            return Err(Admission::Gone);
        };
        if !link.admit() {
            return Err(Admission::Full);
        }
        link.inbox.send(envelope).map_err(|_| {
            link.release_place();
            Admission::Gone
        })
    }

    /// The shard's thread took an admitted message.
    pub(crate) fn taken(&self, shard: usize) {
        if let Some(link) = self.shards.get(shard) {
            link.release_place();
        }
    }

    fn presences(&self) -> MutexGuard<'_, HashMap<CharacterId, Presence>> {
        // Nothing panics while holding the lock.
        self.presences.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `session` let go of `character`: the presence ends if it is still the session's, and so does its claim on the
    /// character's saves.
    pub(crate) fn release(&self, character: CharacterId, session: SessionId) {
        let mut presences = self.presences();
        if presences.get(&character).is_some_and(|p| p.session == session) {
            presences.remove(&character);
        }
        drop(presences);
        self.saves.release(character, session);
    }
}

/// When a task on a shard thread answers ([`Hub::ask_when`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Answer {
    /// As soon as it ran.
    AtOnce,
    /// After the flush of the step it ran in.
    AfterFlush,
}

/// Why a message from the outside did not reach a shard's inbox.
#[derive(Debug)]
pub(crate) enum Admission {
    /// The inbox holds as many such messages as it admits.
    Full,
    /// The shard's thread ended.
    Gone,
}

/// Tells a shard thread that a session's inbound queue went from empty to non-empty: one message per burst (D30).
struct PacketWake {
    inbox: Sender<Envelope>,
    session: SessionId,
}

impl Wake for PacketWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        // A shard that ended has nothing to read the lines with; its sessions end anyway.
        let _ = self
            .inbox
            .send(Envelope::Message(Inbound::Packets { session: self.session }));
    }
}

/// The lobby's way into the world.
#[derive(Debug, Clone)]
pub(crate) struct Gate(pub(crate) Arc<Hub>);

impl WorldGate for Gate {
    fn enter(&self, mut entry: WorldEntry) -> Result<WorldLink, WorldRefused> {
        let hub = &self.0;
        let character = entry.character.id;
        let Some(shard) = hub.shard_of(entry.channel) else {
            tracing::error!(channel = %entry.channel, "no shard owns the channel");
            return Err(WorldRefused);
        };
        let Some(link) = hub.shards.get(shard).filter(|link| link.state() == ShardState::Running) else {
            return Err(WorldRefused);
        };
        // The place in the inbox first: a refused entry must not have taken the character from an older session.
        if !link.admit() {
            tracing::warn!(%character, shard, "the shard's inbox is full: the character is refused");
            return Err(WorldRefused);
        }
        let session = SessionId::new(hub.next_session.fetch_add(1, Ordering::Relaxed));
        // A running shard that still holds the character in the world has not handled the older session's exit yet
        // (it is busy past the lobby's wait for leaving): its final state exists only there, so the entry waits for
        // it (refused: the client signs in again). A shard that no longer runs lost that state with its panic; the
        // entry takes the character over (`docs/spec/world/saves.md` §5).
        let mut presences = hub.presences();
        if let Some(previous) = presences.get(&character)
            && hub
                .shards
                .get(previous.shard)
                .is_some_and(|held| held.state() == ShardState::Running)
        {
            let previous = *previous;
            drop(presences);
            link.release_place();
            tracing::warn!(%character, old = %previous.session, shard = previous.shard,
                "the character is still in the world with an older session whose exit is not handled yet: refused");
            return Err(WorldRefused);
        }
        if let Some(previous) = presences.insert(character, Presence { session, shard }) {
            tracing::warn!(%character, old = %previous.session, new = %session, shard = previous.shard,
                "the character is still held by an older session on a shard that no longer runs; it is taken over");
        }
        drop(presences);
        let wake = Waker::from(Arc::new(PacketWake {
            inbox: link.inbox.clone(),
            session,
        }));
        let (world_link, inbound) = entry.link(LinkId::new(session.get()), wake);

        // An older session whose final save still waits or retries (the lobby's bound on leaving lapsed) is
        // superseded: its later saves are dropped, its newest state comes with this session, and this session's
        // versions start above every version it took (sessions open question 7, `docs/spec/world/saves.md` §5).
        let claimed = hub.saves.claim(character, session, entry.character.save_version);
        // An older session's save landed after the lobby read the row: the character enters as that save stored it,
        // not as the row was read (`docs/spec/world/saves.md` §4).
        // A save still being written hands over its state but not its version: the session keeps the version it read,
        // so it is dirty and writes that state itself (the write in flight may fail).
        if let Some(newer) = claimed.newer {
            tracing::info!(%character, %session, read = entry.character.save_version, newer = newer.version,
                stored = claimed.newer_stored, "the character was saved after it was read: it enters as saved");
            entry.character.stats = newer.snapshot.stats;
            if claimed.newer_stored {
                entry.character.save_version = newer.version;
            }
        }
        // The record keeps the stored version (0 tells the shard the character was never saved, whatever an older
        // session's saves still in flight took); the floor numbers this session's saves above all of them.
        let entering = Entering {
            session,
            account: entry.account,
            role: convert::role(entry.role),
            record: convert::record(&entry.character),
            save_floor: claimed.floor,
            channel: entry.channel,
            slot: entry.character.slot,
            region: entry.region,
            entered: entry.character.stats,
            outbox: entry.outbox,
            inbound,
        };
        if let Err(error) = link.inbox.send(Envelope::Enter(Box::new(entering))) {
            // The thread ended between the state check and here (the stop): its place is given back.
            link.release_place();
            if let Envelope::Enter(entering) = error.0 {
                entering.inbound.close();
            }
            hub.release(character, session);
            return Err(WorldRefused);
        }
        Ok(world_link)
    }

    fn leave(&self, exit: WorldExit, done: ExitCompletion) {
        let session = SessionId::new(exit.link.get());
        let Some(shard) = self.0.shard_of(exit.channel) else {
            done.complete();
            return;
        };
        if let Err(Envelope::Exit { done, .. }) = self.0.send(shard, Envelope::Exit { session, done }) {
            tracing::warn!(%session, character = %exit.character, "the shard is gone; the exit completes without a save");
            done.complete_unsaved();
        }
    }
}
