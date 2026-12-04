//! [`Hub`]: what the lobby's threads, the shard threads and the save worker share: the shards' inboxes and states,
//! which shard owns each channel, and which session holds each character. It is the lobby's [`WorldGate`].

use crate::convert;
use crate::host::{Entering, Envelope};
use crate::saves::SaveWorker;
use ids::{ChannelId, CharacterId};
use lobby::{ExitCompletion, LinkId, WorldEntry, WorldExit, WorldGate, WorldLink, WorldRefused};
use shard::Inbound;
use std::collections::HashMap;
use std::net::SocketAddrV4;
use std::sync::atomic::{AtomicU8, AtomicU64, AtomicUsize, Ordering};
use std::sync::mpsc::Sender;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Wake, Waker};
use tokio::sync::Notify;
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
}

impl ShardLink {
    pub(crate) const fn new(inbox: Sender<Envelope>, limit: usize) -> Self {
        Self {
            inbox,
            state: AtomicU8::new(ShardState::Running as u8),
            admitted: AtomicUsize::new(0),
            limit,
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
    /// Where each channel takes the clients a channel move sends there (`mz`), once the lobby listens
    /// ([`crate::Runtime::publish_channels`]).
    addresses: Mutex<HashMap<ChannelId, SocketAddrV4>>,
    pub(crate) saves: SaveWorker,
    next_session: AtomicU64,
    /// Woken when a shard's state changes.
    pub(crate) changed: Notify,
}

impl Hub {
    pub(crate) fn new(shards: Vec<ShardLink>, shard_of: HashMap<ChannelId, usize>, saves: SaveWorker) -> Self {
        Self {
            shards,
            shard_of,
            presences: Mutex::new(HashMap::new()),
            addresses: Mutex::new(HashMap::new()),
            saves,
            next_session: AtomicU64::new(1),
            changed: Notify::new(),
        }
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

/// The lobby's way into the world.
#[derive(Debug, Clone)]
pub(crate) struct Gate(pub(crate) Arc<Hub>);

impl WorldGate for Gate {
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
