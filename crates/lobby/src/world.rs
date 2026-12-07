//! The hand-over to the world: the only way the lobby reaches it (plan §3: typed messages).
//!
//! When the client answers `OK` with `game_start`, the lobby hands a [`WorldEntry`] to the server's [`WorldGate`],
//! which answers with a [`WorldLink`]: from then on the connection forwards every packet line it reads (keep-alives
//! aside) through the link's inbound queue ([`crate::inbound`]). When the connection ends, the gate hears a
//! [`WorldExit`] with an [`ExitCompletion`]; the session stays *leaving* until the world completes it after the
//! character's final save, or a bounded wait passes (`docs/spec/connection/sessions.md` §1, decision D22).

use crate::inbound::{InboundError, InboundReceiver, InboundSender, inbound_queue};
use crate::sessions::{ChannelMoveError, Sessions, Ticket};
use ids::{AccountId, ChannelId, CharacterId, Class};
use net::Outbox;
use persistence::{Character, NewItem, Role};
use proto::Region;
use std::fmt;
use std::sync::Arc;
use std::task::Waker;
use tokio::time::Instant;

/// A new character's starting items ([`WorldGate::starting_items`]), and the world's hold on them: a content change
/// that removes one of their definitions waits until it is dropped, so the character is stored before that change
/// counts the stored instances (`docs/spec/content/reload.md` §2, "Removed items"; PR #12 P3). The lobby drops it
/// once the character is stored or refused.
#[derive(Default)]
pub struct StartingItems {
    /// The items.
    pub items: Vec<NewItem>,
    /// The skills it starts with (`world.toml`'s `start.skills`, D89), by number.
    pub skills: Vec<u16>,
    /// The hold, if the world keeps one.
    pub hold: Option<Box<dyn Send>>,
}

impl fmt::Debug for StartingItems {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StartingItems")
            .field("items", &self.items)
            .field("skills", &self.skills)
            .field("held", &self.hold.is_some())
            .finish()
    }
}

/// The world's number for a link: whatever it uses to find the session again when the exit comes. The lobby only
/// carries it from [`WorldLink`] to [`WorldExit`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LinkId(u64);

impl LinkId {
    /// The link with this number.
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Its number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for LinkId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}

/// A character entering the world on a channel.
#[derive(Debug, Clone)]
pub struct WorldEntry {
    /// The account playing it.
    pub account: AccountId,
    /// What the account may do.
    pub role: Role,
    /// The character, as stored when it was selected.
    pub character: Character,
    /// The channel.
    pub channel: ChannelId,
    /// The client's region (its language and codepage).
    pub region: Region,
    /// The client's output queue: the world sends to the client through it, each packet's text in the region's
    /// codepage (`Outbox::push_channel_packet`), or bytes it packed once for many clients (`Outbox::push`). Closing
    /// it ends the connection once what is queued is sent.
    pub outbox: Outbox,
    /// The session, for what the world asks of the lobby (a channel move).
    pub session: SessionHandle,
    /// The most bytes of lines the session's inbound queue holds ([`crate::Limits::inbound`]).
    pub(crate) inbound_limit: usize,
}

impl WorldEntry {
    /// The link the world answers [`WorldGate::enter`] with, named `id`, and the world's end of its inbound queue:
    /// `wake` is woken each time lines arrive in an empty queue.
    #[must_use]
    pub fn link(&self, id: LinkId, wake: Waker) -> (WorldLink, InboundReceiver) {
        let (inbound, receiver) = inbound_queue(self.inbound_limit, wake);
        (WorldLink { id, inbound }, receiver)
    }

    /// The most bytes of lines the session's inbound queue holds.
    #[must_use]
    pub const fn inbound_limit(&self) -> usize {
        self.inbound_limit
    }
}

/// The lobby's end of a character in the world: the connection forwards every packet line it reads through it. Made
/// by [`WorldEntry::link`]. Dropping it seals the inbound queue: the lines it forwarded are still drained
/// ([`InboundReceiver::is_sealed`]); the connection drops it before the world hears the exit.
#[derive(Debug)]
pub struct WorldLink {
    id: LinkId,
    inbound: InboundSender,
}

impl WorldLink {
    /// The world's number for it.
    #[must_use]
    pub const fn id(&self) -> LinkId {
        self.id
    }

    /// Queues one packet line for the world (the text after the packet number).
    ///
    /// # Errors
    /// [`InboundError`] when the line is not queued: the connection ends.
    pub fn forward(&self, line: &str) -> Result<(), InboundError> {
        self.inbound.push(line)
    }

    /// Whether the queue is closed (by the world, or by a flood): the connection must end.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.inbound.is_closed()
    }
}

/// A character leaving the world: its connection ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldExit {
    /// The account.
    pub account: AccountId,
    /// The character.
    pub character: CharacterId,
    /// The channel.
    pub channel: ChannelId,
    /// The link the world answered the entry with.
    pub link: LinkId,
}

/// The world's answer to a [`WorldExit`]: the session stays *leaving* (a new login of the account waits, a channel
/// move is not taken yet) until the world calls [`ExitCompletion::complete`] after the character's final save (or
/// [`ExitCompletion::complete_unsaved`] when that save failed for good), or the bounded wait passes
/// (`timeouts.leave`). Dropping it (a panic in the world before the save, a bug) ends the session as an unsaved
/// completion does, with an error in the log: a granted channel move is cancelled.
#[derive(Debug)]
#[must_use = "the session stays leaving until the completion is completed or dropped"]
pub struct ExitCompletion {
    sessions: Arc<Sessions>,
    account: AccountId,
    ticket: Ticket,
    completed: bool,
}

impl ExitCompletion {
    pub(crate) const fn new(sessions: Arc<Sessions>, account: AccountId, ticket: Ticket) -> Self {
        Self {
            sessions,
            account,
            ticket,
            completed: false,
        }
    }

    /// The account of the session leaving.
    #[must_use]
    pub const fn account(&self) -> AccountId {
        self.account
    }

    /// The world is done with the character and its final save is durable (or had nothing to store, or a newer save
    /// superseded it). The session ends, or waits on the target channel when it was moving there.
    pub fn complete(mut self) {
        self.completed = true;
        self.sessions
            .finish_leaving(self.account, self.ticket, true, Instant::now());
    }

    /// The world is done with the character, but its final save failed for good (the last changes are lost). The
    /// session ends, and a channel move granted is cancelled, with an error in the log: the target channel would load
    /// what the save did not store (decision D22).
    pub fn complete_unsaved(mut self) {
        self.completed = true;
        self.sessions
            .finish_leaving(self.account, self.ticket, false, Instant::now());
    }
}

impl Drop for ExitCompletion {
    fn drop(&mut self) {
        if !self.completed {
            tracing::error!(account = %self.account, "the world dropped a character's exit without completing it");
            self.sessions
                .finish_leaving(self.account, self.ticket, false, Instant::now());
        }
    }
}

/// A session in the world, for what the world asks of the lobby about it, bound to one entry into the world: after
/// that entry ends (a channel move enters again with the same session key), it grants nothing. Cheap to clone.
#[derive(Debug, Clone)]
pub struct SessionHandle {
    sessions: Arc<Sessions>,
    account: AccountId,
    ticket: Ticket,
    /// The entry it is bound to.
    entry: u64,
}

impl SessionHandle {
    pub(crate) const fn new(sessions: Arc<Sessions>, account: AccountId, ticket: Ticket, entry: u64) -> Self {
        Self {
            sessions,
            account,
            ticket,
            entry,
        }
    }

    /// The account.
    #[must_use]
    pub const fn account(&self) -> AccountId {
        self.account
    }

    /// Lets the session reconnect on channel `to` once (the cross-channel ticket of a channel move): after its
    /// connection here ends and the world completes its exit, the target channel takes the session's key with a
    /// `DAC` line instead of the account and password, until the ticket expires (`docs/spec/connection/sessions.md`
    /// §3.1). The world then sends `mz` and closes the connection.
    ///
    /// # Errors
    /// [`ChannelMoveError`] when the session is no longer in the world in this handle's entry, already moving, or
    /// already on `to`.
    pub fn grant_channel_move(&self, to: ChannelId) -> Result<(), ChannelMoveError> {
        self.sessions
            .grant_channel_move(self.account, self.ticket, self.entry, to)
    }
}

/// The world did not take a character in (it is shutting down, or its inbox is gone).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldRefused;

impl fmt::Display for WorldRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the world refused the character")
    }
}

impl std::error::Error for WorldRefused {}

/// A question to the world the character screen waits for (it never blocks the world's threads).
pub type GateFuture<T> = core::pin::Pin<Box<dyn core::future::Future<Output = T> + Send>>;

/// The world's inbox, as the lobby sees it. Neither call may block: the world runs on its own threads and the
/// implementation queues the message.
pub trait WorldGate: Send + Sync {
    /// Hands a character over and answers with its link ([`WorldEntry::link`]). On `Err` the connection is closed and
    /// the session ends.
    ///
    /// # Errors
    /// [`WorldRefused`] when the world does not take it.
    fn enter(&self, entry: WorldEntry) -> Result<WorldLink, WorldRefused>;

    /// Tells the world a character's connection ended. By then the link's inbound queue is sealed
    /// ([`InboundReceiver::is_sealed`]): the world drains the lines still queued (they were accepted before the end:
    /// a last `walk` counts) before it handles the exit, and saves after them. The world completes `done` once the
    /// character's final save is durable.
    fn leave(&self, exit: WorldExit, done: ExitCompletion);

    /// Whether `character` is still the world's: held in it, or with a save not settled yet (waiting, being written,
    /// or a joint save or a save with realm rows not stored). Its deletion is refused meanwhile, so a deletion never
    /// races a save that would then fail forever (review R1-16). A world that keeps nothing says no.
    fn is_unsettled(&self, character: CharacterId) -> bool {
        let _ = character;
        false
    }

    /// Tells the world that `character` was deleted on the character screen at `at`, so realm caches (friends,
    /// blacklists) drop it and refresh online lists, and it leaves its family.
    fn character_deleted(&self, character: CharacterId, at: persistence::Timestamp) {
        let _ = (character, at);
    }

    /// Whether `character` is the head of a family: the character screen refuses to delete it (the head hands the
    /// family over or disbands it first: R1-2). A world without families says no.
    fn is_family_head(&self, character: CharacterId) -> GateFuture<bool> {
        let _ = character;
        Box::pin(core::future::ready(false))
    }

    /// Whether `character` has bazaar listings (for sale, sold out or expired, not claimed yet), or one being listed:
    /// the character screen refuses to delete it, so no listing stays searchable and buyable for a deleted seller and
    /// none's gold is stranded (review R1-5). A world without a bazaar says no.
    fn has_bazaar_listings(&self, character: CharacterId) -> GateFuture<bool> {
        let _ = character;
        Box::pin(core::future::ready(false))
    }

    /// The items a new character of `class` starts with, as the content the world runs says (`world.toml`'s
    /// `start.items`, D77): worn ones in their slots, the others in their pockets, with the world's hold on them that
    /// the lobby keeps until the character is stored or refused. A world without content gives none.
    ///
    /// # Errors
    /// Why they cannot be placed (the content's checks refuse such a version, so this is a bug), or why none is made
    /// now (a content change that removes one of them is being committed): the creation is refused, never made
    /// without its items (council P4B, Y10; PR #12 P3).
    fn starting_items(&self, class: Class) -> Result<StartingItems, &'static str> {
        let _ = class;
        Ok(StartingItems::default())
    }
}
