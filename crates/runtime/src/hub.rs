//! [`Hub`]: what the lobby's threads, the shard threads and the save worker share: the shards' inboxes and states,
//! which shard owns each channel, and which session holds each character. It is the lobby's [`WorldGate`].

use crate::convert;
use crate::host::{Entering, Envelope, ShardHost};
use crate::realm_host::RealmLink;
use crate::record::RecordingSlot;
use crate::runtime::RuntimeError;
use crate::saves::SaveWorker;
use control::GameAnswer;
use control::game::GameCommand;
use ids::{ChannelId, CharacterId};
use lobby::{ExitCompletion, LinkId, WorldEntry, WorldExit, WorldGate, WorldLink, WorldRefused};
use shard::Inbound;
use std::collections::HashMap;
use std::net::SocketAddrV4;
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

    /// How many places are taken now.
    #[cfg(test)]
    pub(crate) fn admitted(&self) -> usize {
        self.admitted.load(Ordering::Acquire)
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
    /// Where each channel takes the clients a channel move sends there (`mz`), once the lobby listens
    /// ([`crate::Runtime::publish_channels`]).
    addresses: Mutex<HashMap<ChannelId, SocketAddrV4>>,
    pub(crate) saves: SaveWorker,
    /// The realm's thread (D153).
    pub(crate) realm: Arc<RealmLink>,
    next_session: AtomicU64,
    /// Woken when a shard's state changes.
    pub(crate) changed: Notify,
    /// Where `$` lines go: the in-game command front end, once one is there ([`crate::Runtime::game_commands`]).
    game_commands: Mutex<Option<mpsc::Sender<GameCommand>>>,
    /// The runtime stops (or is dropped): a shard running a clock change's due work goes back to its inbox, where the
    /// stop waits.
    stopping: AtomicBool,
    /// The characters, by name, whose sessions have the ends of their map joins marked (`packets.mark_joins`,
    /// development only; a scenario's few): read once per entry.
    join_marks: Mutex<Vec<Box<str>>>,
}

impl Hub {
    pub(crate) fn new(
        shards: Vec<ShardLink>,
        shard_of: HashMap<ChannelId, usize>,
        saves: SaveWorker,
        realm: Arc<RealmLink>,
    ) -> Self {
        Self {
            shards,
            shard_of,
            presences: Mutex::new(HashMap::new()),
            addresses: Mutex::new(HashMap::new()),
            saves,
            realm,
            next_session: AtomicU64::new(1),
            changed: Notify::new(),
            game_commands: Mutex::new(None),
            stopping: AtomicBool::new(false),
            join_marks: Mutex::new(Vec::new()),
        }
    }

    /// Marks the ends of the map joins of the character named `name` (without case) from its next entry on, or no
    /// longer.
    pub(crate) fn mark_joins(&self, name: &str, marked: bool) {
        let mut marks = self.join_marks.lock().unwrap_or_else(PoisonError::into_inner);
        marks.retain(|marked| !marked.eq_ignore_ascii_case(name));
        if marked {
            marks.push(name.into());
        }
    }

    /// Whether the ends of the map joins of the character named `name` are marked.
    pub(crate) fn marks_joins(&self, name: &str) -> bool {
        self.join_marks
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .iter()
            .any(|marked| marked.eq_ignore_ascii_case(name))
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
        let answer = self.enqueue(shard, when, task)?;
        answer.await.map_err(|_| RuntimeError::ShardGone)
    }

    /// Queues `task` on the thread of `shard` as [`Hub::ask_when`] does, now (not when a future is first polled): the
    /// receiver gets its answer. For a task that must be in the inbox before what the caller sends next (a reload's
    /// item block before its lift, PR #12 Q1).
    ///
    /// # Errors
    /// [`RuntimeError::Busy`] or [`RuntimeError::ShardGone`].
    pub(crate) fn enqueue<T: Send + 'static>(
        &self,
        shard: usize,
        when: Answer,
        task: impl FnOnce(&mut ShardHost) -> T + Send + 'static,
    ) -> Result<oneshot::Receiver<T>, RuntimeError> {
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
        Ok(answer)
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

    /// Records where `channel` takes clients.
    pub(crate) fn publish(&self, channel: ChannelId, address: SocketAddrV4) {
        // Nothing panics while holding the lock.
        self.addresses
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .insert(channel, address);
    }

    /// Where `channel` takes clients, if the lobby published it.
    pub(crate) fn address(&self, channel: ChannelId) -> Option<SocketAddrV4> {
        self.addresses
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .get(&channel)
            .copied()
    }

    /// Whether the shard of `channel` takes characters.
    pub(crate) fn takes_characters(&self, channel: ChannelId) -> bool {
        self.shard_of(channel)
            .and_then(|shard| self.shards.get(shard))
            .is_some_and(|link| link.state() == ShardState::Running)
    }

    fn presences(&self) -> MutexGuard<'_, HashMap<CharacterId, Presence>> {
        // Nothing panics while holding the lock.
        self.presences.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// `session`, on `shard`, takes `character` in the world (`docs/spec/world/saves.md` §5), unless an older session
    /// still holds it on another shard that runs: that shard has not handled the older session's exit yet (it is busy
    /// past the lobby's wait for leaving), and the older session's final state exists only there.
    pub(crate) fn take(&self, character: CharacterId, session: SessionId, shard: usize) -> Take {
        let mut presences = self.presences();
        if let Some(previous) = presences.get(&character)
            && previous.shard != shard
            && self
                .shards
                .get(previous.shard)
                .is_some_and(|link| link.state() == ShardState::Running)
        {
            return Take::Held {
                session: previous.session,
                shard: previous.shard,
            };
        }
        match presences.insert(character, Presence { session, shard }) {
            None => Take::Free,
            Some(previous) => Take::Superseded {
                session: previous.session,
                shard: previous.shard,
            },
        }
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

/// What [`Hub::take`] found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Take {
    /// No session held the character: the new one holds it now.
    Free,
    /// An older session held it, on this shard or on one that no longer runs: the new one holds it now, and the older
    /// one is superseded.
    Superseded { session: SessionId, shard: usize },
    /// An older session holds it on another shard that runs: nothing changed, the entry is refused.
    Held { session: SessionId, shard: usize },
}

/// The lobby's way into the world, and to the content it runs (a new character's starting items).
#[derive(Debug, Clone)]
pub(crate) struct Gate(pub(crate) Arc<Hub>, pub(crate) crate::runtime::ContentReader);

impl WorldGate for Gate {
    fn starting_items(&self, class: ids::Class) -> Result<lobby::StartingItems, &'static str> {
        let (items, hold) = self.1.starting_items(class)?;
        Ok(lobby::StartingItems {
            items,
            skills: self.1.starting_skills(class),
            hold: Some(Box::new(hold)),
        })
    }

    fn is_unsettled(&self, character: ids::CharacterId) -> bool {
        self.0.saves.is_unsettled(character)
    }

    fn character_deleted(&self, character: ids::CharacterId, at: persistence::Timestamp) {
        self.0.realm.character_deleted(character, at.unix_micros());
    }

    fn is_family_head(&self, character: ids::CharacterId) -> lobby::GateFuture<bool> {
        let hub = Arc::clone(&self.0);
        // A realm that is gone cannot tell: the deletion is refused (the world is stopping).
        Box::pin(async move { hub.realm.is_family_head(character).await.unwrap_or(true) })
    }

    fn has_bazaar_listings(&self, character: ids::CharacterId) -> lobby::GateFuture<bool> {
        let hub = Arc::clone(&self.0);
        // A realm that is gone cannot tell: the deletion is refused (the world is stopping).
        Box::pin(async move { hub.realm.has_bazaar_listings(character).await.unwrap_or(true) })
    }

    fn enter(&self, entry: WorldEntry) -> Result<WorldLink, WorldRefused> {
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
        let wake = Waker::from(Arc::new(PacketWake {
            inbox: link.inbox.clone(),
            session,
        }));
        let (world_link, inbound) = entry.link(LinkId::new(session.get()), wake);
        // The takeover of an older session that still holds the character (its presence and its claim on the
        // character's saves) is the shard thread's, once it takes the entry: an entry the shard refuses (stopped,
        // poisoned) takes nothing from the older session (`docs/spec/world/saves.md` §5).
        let entering = Entering {
            session,
            account: entry.account,
            role: convert::role(entry.role),
            character: entry.character,
            channel: entry.channel,
            region: entry.region,
            outbox: entry.outbox,
            inbound,
            handle: entry.session,
        };
        if let Err(error) = link.inbox.send(Envelope::Enter(Box::new(entering))) {
            // The thread ended between the state check and here (the stop): its place is given back.
            link.release_place();
            if let Envelope::Enter(entering) = error.0 {
                entering.inbound.close();
            }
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
