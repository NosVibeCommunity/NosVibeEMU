//! The session registry: at most one session per account, across the login and every channel.
//!
//! A session is born when the login succeeds: it gets a random session key, which the server list hands to the client
//! and the channel handshake must present. It then moves through the states of plan §3:
//!
//! ```text
//!   login ok           handshake ok                game_start              connection ends         final save
//! ──────────► Issued ──────────────► ChoosingCharacter ──────────► InWorld ─────────────────► Leaving ───────────► (gone)
//!               │ expires, or a new                                   │ channel move granted          │ moving
//!               ▼ login replaces it                                   ▼                               ▼
//!             (gone)                                        InWorld (moving) ──► Leaving ──► Moving ──► ChoosingCharacter
//!                                                                                              DAC on the target channel
//! ```
//!
//! *Authenticating* is the login and the handshake themselves (no entry yet, or `Issued`). *Leaving* lasts from the
//! end of the connection of a session in the world until the world's final save of its character (decision D22): a
//! login of the account waits for it, bounded. A new login of the account replaces an `Issued` session (the client
//! went back to the server list) and is refused while the account is on a channel, leaving or moving, as the
//! reference server's session service does (`docs/spec/connection/sessions.md`). All transitions happen under one
//! lock, so two logins of one account at once cannot both win.
//!
//! Each issuance is a [`Ticket`]: the key and a number no other issuance gets. A handshake claims, and a connection
//! releases, by ticket, never by key alone: a key comes free again when its session expires or is replaced, and a
//! handshake that authenticated against the old session must not take the new one. A channel move keeps the ticket:
//! the target channel takes the same key once. As the ticket survives every move, the target channel waits for and
//! claims one move, a [`ChannelMove`]: the ticket and the entry into the world that was granted it.

use crate::world::{ExitCompletion, LinkId, SessionHandle, WorldExit, WorldGate};
use ids::{AccountId, ChannelId, CharacterId};
use net::Outbox;
use persistence::LoginName;
use proto::Region;
use proto::channel::SessionKey;
use std::collections::{HashMap, HashSet, VecDeque};
use std::num::NonZeroU64;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::sync::Notify;
use tokio::time::Instant;

/// How the account signed in, which decides what the channel handshake accepts as its password.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginMethod {
    /// `NoS0575`: the handshake must carry the account's password.
    Password,
    /// `NoS0577`: the handshake carries the launcher's placeholder (`thisisgfmode`) or the password.
    Launcher,
}

/// Where a session is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SessionState {
    /// Signed in on the login; waiting for the channel handshake until `expires`.
    Issued {
        /// When the session key stops working.
        expires: Instant,
    },
    /// On a channel, on the character screen.
    ChoosingCharacter {
        /// The channel.
        channel: ChannelId,
    },
    /// On a channel, its character handed over to the world.
    InWorld {
        /// The channel.
        channel: ChannelId,
        /// The character.
        character: CharacterId,
        /// The channel the world granted a move to, if it did: when the connection ends, the session waits there.
        moving_to: Option<ChannelId>,
    },
    /// The connection ended; the world is saving the character for the last time. Off every channel.
    Leaving {
        /// The character.
        character: CharacterId,
        /// When the wait for the world gives up (an error in the log) and the session counts as gone.
        until: Instant,
        /// The channel move granted before the connection ended, if one was.
        moving_to: Option<ChannelId>,
    },
    /// Saved and off every channel, waiting for the client on the channel it moves to, until `expires`.
    Moving {
        /// The target channel, the only one that takes the session.
        to: ChannelId,
        /// The character, the only one the target channel selects.
        character: CharacterId,
        /// When the cross-channel ticket stops working.
        expires: Instant,
    },
}

impl SessionState {
    /// The channel the session is on, if it is on one (its connection holds it there).
    #[must_use]
    pub const fn channel(self) -> Option<ChannelId> {
        match self {
            Self::Issued { .. } | Self::Leaving { .. } | Self::Moving { .. } => None,
            Self::ChoosingCharacter { channel } | Self::InWorld { channel, .. } => Some(channel),
        }
    }

    /// When the state ends by itself, if it does: the key's expiry, the end of the wait for the world, the ticket's
    /// expiry.
    #[must_use]
    pub const fn deadline(self) -> Option<Instant> {
        match self {
            Self::Issued { expires } | Self::Moving { expires, .. } => Some(expires),
            Self::Leaving { until, .. } => Some(until),
            Self::ChoosingCharacter { .. } | Self::InWorld { .. } => None,
        }
    }

    /// Whether the state has ended by itself at `now`: the session then counts as gone.
    #[must_use]
    pub fn lapsed(self, now: Instant) -> bool {
        self.deadline().is_some_and(|deadline| now >= deadline)
    }
}

/// One issuance of a session: its key, and a number that tells it apart from every other issuance, also from a later
/// one that drew the same key. Only [`Sessions::issue`] makes one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ticket {
    key: SessionKey,
    issuance: NonZeroU64,
}

impl Ticket {
    /// The session key the client presents.
    #[must_use]
    pub const fn key(self) -> SessionKey {
        self.key
    }
}

/// One channel move of a session: its issuance and the number of the entry into the world that was granted the move.
/// The ticket survives every move; the entry does not (the session enters again after each), so a target channel's
/// handshake that found one move waits for and claims that move only, never a later one of the same session. Only
/// [`Session::channel_move`] makes one.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChannelMove {
    ticket: Ticket,
    entry: u64,
}

impl ChannelMove {
    /// The issuance of the session that moves.
    #[must_use]
    pub const fn ticket(self) -> Ticket {
        self.ticket
    }

    /// Whether `session` is still on this move (whatever its state).
    fn is_of(self, session: &Session) -> bool {
        session.ticket == self.ticket && session.entry == self.entry
    }
}

/// A session as the registry keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// The account.
    pub account: AccountId,
    /// Its login name, which the handshake's account line must repeat.
    pub login: LoginName,
    /// Its issuance: the key and what tells it apart.
    pub ticket: Ticket,
    /// How it signed in.
    pub method: LoginMethod,
    /// The client's region (its codepage on the channel).
    pub region: Region,
    /// Where it is.
    pub state: SessionState,
    /// The number of its latest entry into the world (0 before the first): a [`SessionHandle`] is bound to the entry
    /// it was made for, as the ticket survives a channel move.
    entry: u64,
    /// Ended from outside ([`Sessions::end_account`], a ban): its connection is closing; it enters the world no more and
    /// is granted no channel move.
    ended: bool,
}

impl Session {
    /// The channel move it is on, if it is on one: in the world with a move granted, leaving with one, or waiting on
    /// the target channel ([`SessionState::Moving`]).
    #[must_use]
    pub const fn channel_move(&self) -> Option<ChannelMove> {
        match self.state {
            SessionState::InWorld { moving_to: Some(_), .. }
            | SessionState::Leaving { moving_to: Some(_), .. }
            | SessionState::Moving { .. } => Some(ChannelMove {
                ticket: self.ticket,
                entry: self.entry,
            }),
            _ => None,
        }
    }
}

/// An account that just signed in on the login, for [`Sessions::issue`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedIn {
    /// The account.
    pub account: AccountId,
    /// Its login name.
    pub login: LoginName,
    /// How it signed in.
    pub method: LoginMethod,
    /// The client's region.
    pub region: Region,
    /// When its session key stops working if no handshake takes it.
    pub expires: Instant,
}

/// Why a session cannot be issued.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IssueError {
    /// The account is on a channel.
    AlreadyConnected,
    /// Another session has this key, or the session it would replace (the caller draws another).
    KeyInUse,
}

/// Why an account cannot be held ([`Sessions::hold_account`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldError {
    /// The account has a session: signed in, on a channel, in the world, leaving or moving.
    HasSession,
    /// The account is held already.
    Held,
}

/// An account kept out of the lobby while it lives: no login of it gets a session ([`IssueError::AlreadyConnected`]).
/// Made by [`Sessions::hold_account`]; dropping it lets logins in again.
#[derive(Debug)]
pub struct AccountHold {
    sessions: Arc<Sessions>,
    account: AccountId,
}

impl Drop for AccountHold {
    fn drop(&mut self) {
        self.sessions.inner().held.remove(&self.account);
    }
}

/// Why a handshake cannot take its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimError {
    /// No session of this issuance waits for a handshake (expired, replaced, or already taken).
    NoSession,
    /// The channel has as many sessions as its capacity.
    ChannelFull,
    /// The session moves to another channel than this one.
    WrongChannel,
}

/// Why the world cannot move a session to another channel.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelMoveError {
    /// The session of this issuance is not in the world (its connection ended, or it was replaced).
    NotInWorld,
    /// A move was granted already.
    AlreadyMoving,
    /// The session is on that channel.
    SameChannel,
}

impl std::fmt::Display for ChannelMoveError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::NotInWorld => "the session is not in the world",
            Self::AlreadyMoving => "the session already moves to a channel",
            Self::SameChannel => "the session is on that channel",
        })
    }
}

impl std::error::Error for ChannelMoveError {}

/// How long the states that end by themselves last after they start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionBounds {
    /// How long a session waits for the world's final save after its connection ended (`timeouts.leave`).
    pub leave: Duration,
    /// How long the target channel of a channel move takes the session, from the world's final save on. The
    /// reference server keeps a session for 4 minutes after its last sign of life, like a new session key.
    pub move_ticket: Duration,
}

impl Default for SessionBounds {
    fn default() -> Self {
        Self {
            leave: Duration::from_secs(30),
            move_ticket: Duration::from_secs(240),
        }
    }
}

/// The registry. One per server; every login and channel task shares it.
#[derive(Debug, Default)]
pub struct Sessions {
    inner: Mutex<Inner>,
    bounds: SessionBounds,
    /// Wakes whoever waits for a session to go on out of the world: to stop leaving ([`Sessions::settled`]), or to
    /// become a claimable move ([`Sessions::move_settled`]).
    left: Notify,
    /// Wakes the watch over leaving sessions ([`Sessions::expire_leaving`]) when one starts leaving.
    leaving_started: Notify,
}

#[derive(Debug, Default)]
struct Inner {
    by_account: HashMap<AccountId, Session>,
    by_key: HashMap<SessionKey, AccountId>,
    on_channel: HashMap<ChannelId, usize>,
    /// The number of the last issuance.
    issued: u64,
    /// Every state that ends by itself but leaving (an issued key, a moving session), in the order it started, with
    /// its deadline. States of one kind all last as long, so the front is (nearly) the next to end, and the sweep
    /// pops only ended entries from the front: its cost follows the sessions that end, not everyone online. An entry
    /// whose session has moved on (claimed, replaced, released, or in a later state) is skipped. Kinds last
    /// differently, so an entry can wait behind a longer one for at most the longest bound; every reader still checks
    /// the deadline itself ([`SessionState::lapsed`]), so a late sweep is harmless.
    expiring: VecDeque<(Instant, AccountId, Ticket)>,
    /// The leaving sessions, apart, in deadline order ([`Inner::push_leaving`]; all wait as long, so nearly always the
    /// order they started), so the front is always the next to lapse ([`Sessions::expire_leaving`] waits for it). An
    /// entry whose session has moved on is skipped.
    leaving: VecDeque<(Instant, AccountId, Ticket)>,
    /// The number of the last entry into the world.
    entered: u64,
    /// Accounts kept out while something outside the lobby changes them ([`AccountHold`]).
    held: HashSet<AccountId>,
    /// The output queue of each session on a channel ([`Sessions::watch`]), with its issuance: what
    /// [`Sessions::end_account`] closes to end the connection. Gone when the connection ends.
    outboxes: HashMap<AccountId, (Ticket, Outbox)>,
}

impl Sessions {
    /// An empty registry with the default bounds.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// An empty registry with these bounds.
    #[must_use]
    pub fn with_bounds(bounds: SessionBounds) -> Self {
        Self {
            bounds,
            ..Self::default()
        }
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        // Every method leaves the maps consistent before anything that could panic.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts a session with `key` for an account that just signed in, replacing a session of it that still waits for
    /// its handshake (or whose leaving or move lapsed). Returns the session's ticket.
    ///
    /// # Errors
    /// [`IssueError::AlreadyConnected`] when the account is on a channel, leaving or moving, or held
    /// ([`Sessions::hold_account`]); [`IssueError::KeyInUse`]
    /// when any session has the key, including the one this login replaces (the caller draws another: a handshake
    /// that read the old session must never find the new one under the same key).
    pub fn issue(&self, login: SignedIn, key: SessionKey, now: Instant) -> Result<Ticket, IssueError> {
        let mut inner = self.inner();
        inner.forget_lapsed(now);
        match inner.by_account.get(&login.account) {
            Some(old) if holds_account(old.state, now) => return Err(IssueError::AlreadyConnected),
            _ if inner.held.contains(&login.account) => return Err(IssueError::AlreadyConnected),
            _ => {}
        }
        if let Some(&holder) = inner.by_key.get(&key) {
            // The sweep pops in start order, so a lapsed session can wait behind a live one for a while (see
            // `expiring`); its key is free all the same.
            let lapsed = inner
                .by_account
                .get(&holder)
                .is_some_and(|session| session.ticket.key == key && session.state.lapsed(now));
            if !lapsed || holder == login.account {
                return Err(IssueError::KeyInUse);
            }
            inner.forget(holder, now);
        }
        // The session replaced, if any: waiting for a handshake, or its leaving or move lapsed.
        inner.forget(login.account, now);
        // A `u64` counted up by one per login does not wrap in the life of a process.
        inner.issued = inner.issued.saturating_add(1);
        let issuance = NonZeroU64::new(inner.issued).unwrap_or(NonZeroU64::MAX);
        let ticket = Ticket { key, issuance };
        inner.by_key.insert(key, login.account);
        inner.expiring.push_back((login.expires, login.account, ticket));
        inner.by_account.insert(
            login.account,
            Session {
                account: login.account,
                login: login.login,
                ticket,
                method: login.method,
                region: login.region,
                state: SessionState::Issued { expires: login.expires },
                entry: 0,
                ended: false,
            },
        );
        Ok(ticket)
    }

    /// Keeps `account` out of the lobby while the returned hold lives, if it has no session at `now` (none, or one
    /// that lapsed): a login of it is refused as already connected. For a change to the account's stored characters
    /// that a session must not see half done (`fixture.apply`): with no session, no client has read a character it
    /// could enter the world with, and none can sign in until the change is over.
    ///
    /// # Errors
    /// [`HoldError::HasSession`] when the account has a session that has not lapsed (signed in and waiting for its
    /// handshake included); [`HoldError::Held`] when another hold has it.
    pub fn hold_account(self: &Arc<Self>, account: AccountId, now: Instant) -> Result<AccountHold, HoldError> {
        let mut inner = self.inner();
        inner.forget_lapsed(now);
        if inner.by_account.get(&account).is_some_and(|s| !s.state.lapsed(now)) {
            return Err(HoldError::HasSession);
        }
        if !inner.held.insert(account) {
            return Err(HoldError::Held);
        }
        Ok(AccountHold {
            sessions: Arc::clone(self),
            account,
        })
    }

    /// Whether the account is on a channel, leaving it or moving to another at `now`: a login of it is refused.
    #[must_use]
    pub fn is_online(&self, account: AccountId, now: Instant) -> bool {
        self.inner()
            .by_account
            .get(&account)
            .is_some_and(|s| holds_account(s.state, now))
    }

    /// Waits until the account's session is no longer leaving (the world completed its exit, or the wait for it
    /// lapsed), at most until `deadline`. Returns `false` when `deadline` came first.
    pub async fn settled(&self, account: AccountId, deadline: Instant) -> bool {
        self.wait_while(account, deadline, |session, now| match session.state {
            SessionState::Leaving { until, .. } if now < until => Some(until),
            _ => None,
        })
        .await
    }

    /// Waits until `granted`, a channel move, can be taken ([`Sessions::claim_move`]): while its session is still in
    /// the world with that move granted (the old connection has not ended yet: the client may reconnect as soon as it
    /// reads `mz`, before the old connection's task has told the registry) or leaving with it (the world's final
    /// save), at most until `deadline`. Returns `false` when `deadline` came first; `true` once neither holds,
    /// whatever the session became (the claim then decides). A later move of the same session is not waited for.
    pub async fn move_settled(&self, granted: ChannelMove, deadline: Instant) -> bool {
        let Some(account) = self.inner().by_key.get(&granted.ticket.key).copied() else {
            return true;
        };
        self.wait_while(account, deadline, |session, now| {
            if !granted.is_of(session) {
                return None;
            }
            match session.state {
                // No deadline of its own: the old connection's end (a notification) moves it on.
                SessionState::InWorld { moving_to: Some(_), .. } => Some(deadline),
                SessionState::Leaving {
                    until,
                    moving_to: Some(_),
                    ..
                } if now < until => Some(until),
                _ => None,
            }
        })
        .await
    }

    /// Waits while `waiting` gives the account's session (at `now`) a time to look again by, at most until
    /// `deadline`; woken early by every transition out of the world ([`Sessions::left`]). Returns `false` when
    /// `deadline` came first.
    async fn wait_while(
        &self,
        account: AccountId,
        deadline: Instant,
        waiting: impl Fn(&Session, Instant) -> Option<Instant>,
    ) -> bool {
        loop {
            // Registered before the check, so a transition between the check and the wait is not missed.
            let notified = self.left.notified();
            let mut notified = std::pin::pin!(notified);
            notified.as_mut().enable();
            let now = Instant::now();
            let Some(until) = self
                .inner()
                .by_account
                .get(&account)
                .and_then(|session| waiting(session, now))
            else {
                return true;
            };
            if now >= deadline {
                return false;
            }
            // Woken by a transition, or at the end of the state's own wait (it lapses then).
            let _ = tokio::time::timeout_at(until.min(deadline), notified).await;
        }
    }

    /// The session that waits for a handshake with `key`, if it has not expired.
    #[must_use]
    pub fn pending(&self, key: SessionKey, now: Instant) -> Option<Session> {
        let inner = self.inner();
        let account = inner.by_key.get(&key)?;
        let session = inner.by_account.get(account)?;
        match session.state {
            SessionState::Issued { expires } if now < expires => Some(session.clone()),
            _ => None,
        }
    }

    /// The session with `key` that moves to another channel: in the world with a move granted (its old connection
    /// may not have ended yet when the client reconnects), leaving with one, or waiting on the target channel
    /// ([`SessionState::Moving`]), if that has not lapsed.
    #[must_use]
    pub fn moving(&self, key: SessionKey, now: Instant) -> Option<Session> {
        let inner = self.inner();
        let account = inner.by_key.get(&key)?;
        let session = inner.by_account.get(account)?;
        match session.state {
            SessionState::InWorld { moving_to: Some(_), .. }
            | SessionState::Leaving { moving_to: Some(_), .. }
            | SessionState::Moving { .. }
                if !session.state.lapsed(now) =>
            {
                Some(session.clone())
            }
            _ => None,
        }
    }

    /// Moves the session of `ticket` onto `channel`, if it still waits for its handshake and the channel has room
    /// (`bypass_capacity` lets moderators in anyway). Of two handshakes with one ticket, one wins; a ticket whose
    /// session expired or was replaced takes nothing, even if its key was issued again since.
    ///
    /// # Errors
    /// [`ClaimError`] when the session cannot be taken.
    pub fn claim(
        &self,
        ticket: Ticket,
        channel: ChannelId,
        capacity: usize,
        bypass_capacity: bool,
        now: Instant,
    ) -> Result<Session, ClaimError> {
        let mut inner = self.inner();
        let account = *inner.by_key.get(&ticket.key).ok_or(ClaimError::NoSession)?;
        let load = inner.on_channel.get(&channel).copied().unwrap_or(0);
        let session = inner.by_account.get_mut(&account).ok_or(ClaimError::NoSession)?;
        if session.ticket != ticket {
            return Err(ClaimError::NoSession);
        }
        match session.state {
            SessionState::Issued { expires } if now < expires => {}
            _ => return Err(ClaimError::NoSession),
        }
        if load >= capacity && !bypass_capacity {
            return Err(ClaimError::ChannelFull);
        }
        session.state = SessionState::ChoosingCharacter { channel };
        let claimed = session.clone();
        *inner.on_channel.entry(channel).or_insert(0) += 1;
        Ok(claimed)
    }

    /// Moves the session on `granted`, a channel move that waits for the client on `channel`, onto it (the target
    /// channel's `DAC` handshake). Once: the session is then on the character screen of `channel`. The channel's
    /// capacity is not checked: the world granted the move (reference server: cross-channel authentication). Returns
    /// the session and the character the move is for.
    ///
    /// # Errors
    /// [`ClaimError::NoSession`] when that move does not wait for the client (it was taken, it expired, it is still
    /// leaving, or the session has moved on to a later move); [`ClaimError::WrongChannel`] when it goes to another
    /// channel.
    pub fn claim_move(
        &self,
        granted: ChannelMove,
        channel: ChannelId,
        now: Instant,
    ) -> Result<(Session, CharacterId), ClaimError> {
        let mut inner = self.inner();
        let account = *inner.by_key.get(&granted.ticket.key).ok_or(ClaimError::NoSession)?;
        let session = inner.by_account.get_mut(&account).ok_or(ClaimError::NoSession)?;
        if !granted.is_of(session) {
            return Err(ClaimError::NoSession);
        }
        let character = match session.state {
            SessionState::Moving { to, character, expires } if now < expires => {
                if to != channel {
                    return Err(ClaimError::WrongChannel);
                }
                character
            }
            _ => return Err(ClaimError::NoSession),
        };
        session.state = SessionState::ChoosingCharacter { channel };
        let claimed = session.clone();
        *inner.on_channel.entry(channel).or_insert(0) += 1;
        Ok((claimed, character))
    }

    /// Records that the session's character was handed over to the world. Returns `false` (and changes nothing)
    /// when the session of this ticket is not on the character screen.
    pub fn enter_world(&self, account: AccountId, ticket: Ticket, character: CharacterId) -> bool {
        let mut inner = self.inner();
        inner.entered = inner.entered.saturating_add(1);
        let entry = inner.entered;
        let Some(session) = inner.by_account.get_mut(&account) else {
            return false;
        };
        match session.state {
            SessionState::ChoosingCharacter { channel } if session.ticket == ticket && !session.ended => {
                session.state = SessionState::InWorld {
                    channel,
                    character,
                    moving_to: None,
                };
                session.entry = entry;
                true
            }
            _ => false,
        }
    }

    /// Grants the session of `ticket`, in the world in its entry number `entry`, a move to channel `to`
    /// ([`SessionHandle::grant_channel_move`]).
    ///
    /// # Errors
    /// [`ChannelMoveError`] when the session is not in the world in that entry, already moving, or on `to`.
    pub(crate) fn grant_channel_move(
        &self,
        account: AccountId,
        ticket: Ticket,
        entry: u64,
        to: ChannelId,
    ) -> Result<(), ChannelMoveError> {
        let mut inner = self.inner();
        let session = inner
            .by_account
            .get_mut(&account)
            .filter(|session| session.ticket == ticket && session.entry == entry && !session.ended)
            .ok_or(ChannelMoveError::NotInWorld)?;
        let SessionState::InWorld { channel, moving_to, .. } = &mut session.state else {
            return Err(ChannelMoveError::NotInWorld);
        };
        if moving_to.is_some() {
            return Err(ChannelMoveError::AlreadyMoving);
        }
        if *channel == to {
            return Err(ChannelMoveError::SameChannel);
        }
        *moving_to = Some(to);
        Ok(())
    }

    /// The connection of the session of `ticket`, in the world, ended: the session leaves its channel and waits for
    /// the world's final save, at most the leave bound. Returns `false` (and changes nothing) when the session of this
    /// ticket is not in the world.
    fn start_leaving(&self, account: AccountId, ticket: Ticket, now: Instant) -> bool {
        let started = self.start_leaving_locked(account, ticket, now);
        if started {
            // A target channel may wait for the move to go on ([`Sessions::move_settled`]).
            self.left.notify_waiters();
            // The watch over leaving sessions waits for the new one's bound (a permit is kept if it is not waiting).
            self.leaving_started.notify_one();
        }
        started
    }

    fn start_leaving_locked(&self, account: AccountId, ticket: Ticket, now: Instant) -> bool {
        let mut inner = self.inner();
        let Some(session) = inner.by_account.get_mut(&account).filter(|s| s.ticket == ticket) else {
            return false;
        };
        let SessionState::InWorld {
            channel,
            character,
            moving_to,
        } = session.state
        else {
            return false;
        };
        let until = now
            .checked_add(self.bounds.leave)
            .unwrap_or_else(crate::channel::far_future);
        session.state = SessionState::Leaving {
            character,
            until,
            moving_to,
        };
        inner.outboxes.remove(&account);
        inner.leave_channel(channel);
        inner.push_leaving(until, account, ticket);
        true
    }

    /// The world completed the exit of the session of `ticket`: the session ends, or, when the final save is durable
    /// (`saved`), waits on the channel it moves to for the move's lifetime. Without a durable save a granted move is
    /// cancelled (logged): the target channel would load what the save did not store (D22). A session whose wait
    /// lapsed is gone: it is forgotten (with the error in the log) and never revived, also when no login came in
    /// between. A session no longer leaving (a new login took the account) is left alone.
    pub(crate) fn finish_leaving(&self, account: AccountId, ticket: Ticket, saved: bool, now: Instant) {
        {
            let mut inner = self.inner();
            let Some(session) = inner.by_account.get_mut(&account).filter(|s| s.ticket == ticket) else {
                return;
            };
            let SessionState::Leaving {
                character, moving_to, ..
            } = session.state
            else {
                return;
            };
            if session.state.lapsed(now) {
                inner.forget(account, now);
                drop(inner);
                self.left.notify_waiters();
                return;
            }
            match moving_to {
                Some(to) if !saved => {
                    tracing::error!(%account, %character, %to, "the channel move is cancelled: the final save is not durable");
                    inner.by_account.remove(&account);
                    inner.by_key.remove(&ticket.key);
                }
                Some(to) => {
                    let expires = now
                        .checked_add(self.bounds.move_ticket)
                        .unwrap_or_else(crate::channel::far_future);
                    session.state = SessionState::Moving { to, character, expires };
                    inner.expiring.push_back((expires, account, ticket));
                }
                None => {
                    inner.by_account.remove(&account);
                    inner.by_key.remove(&ticket.key);
                }
            }
        }
        self.left.notify_waiters();
    }

    /// Ends the session of `account` with this ticket (the connection that holds it has ended, outside the world). A
    /// newer session of the account stays.
    pub fn release(&self, account: AccountId, ticket: Ticket) {
        let mut inner = self.inner();
        let Some(session) = inner.by_account.get(&account) else {
            return;
        };
        if session.ticket != ticket {
            return;
        }
        let channel = session.state.channel();
        inner.by_account.remove(&account);
        inner.by_key.remove(&ticket.key);
        inner.outboxes.remove(&account);
        if let Some(channel) = channel {
            inner.leave_channel(channel);
        }
    }

    /// Holds `claimed`, a session [`Sessions::claim`] or [`Sessions::claim_move`] just moved onto a channel, until the
    /// guard is dropped; the world hears of the end through `world`. `None` when the session is not on a channel.
    #[must_use]
    pub fn hold<'a>(self: &Arc<Self>, claimed: &Session, world: &'a dyn WorldGate) -> Option<SessionGuard<'a>> {
        Some(SessionGuard {
            sessions: Arc::clone(self),
            world,
            account: claimed.account,
            ticket: claimed.ticket,
            channel: claimed.state.channel()?,
            in_world: None,
        })
    }

    /// A handle on the session of `ticket`, for the world, bound to its current entry into the world: once that entry
    /// is over (after a channel move, the session enters again with the same ticket), the handle grants nothing.
    #[must_use]
    pub fn handle(self: &Arc<Self>, account: AccountId, ticket: Ticket) -> SessionHandle {
        let entry = self
            .inner()
            .by_account
            .get(&account)
            .filter(|session| session.ticket == ticket && matches!(session.state, SessionState::InWorld { .. }))
            .map_or(0, |session| session.entry);
        SessionHandle::new(Arc::clone(self), account, ticket, entry)
    }

    /// Watches the leaving sessions: each whose wait for the world lapses is forgotten at its bound, with the error in
    /// the log, also when no completion and no login comes. Never returns; the lobby runs one per registry and stops it
    /// with the lobby. One task for every leaving session: it waits for the next bound only.
    pub(crate) async fn expire_leaving(&self) {
        loop {
            let (next, forgot) = self.inner().expire_leaving(Instant::now());
            if forgot {
                self.left.notify_waiters();
            }
            match next {
                Some(next) => {
                    let _ = tokio::time::timeout_at(next, self.leaving_started.notified()).await;
                }
                None => self.leaving_started.notified().await,
            }
        }
    }

    /// Lets [`Sessions::end_account`] end the connection of the session of `ticket`, just claimed onto a channel, by
    /// closing `outbox`, its output queue (the connection ends when its output has). Returns `false`, keeping nothing,
    /// when the session was ended (or is gone) since its claim: the caller ends the connection.
    pub fn watch(&self, account: AccountId, ticket: Ticket, outbox: &Outbox) -> bool {
        let mut inner = self.inner();
        let live = inner
            .by_account
            .get(&account)
            .is_some_and(|session| session.ticket == ticket && !session.ended && session.state.channel().is_some());
        if live {
            inner.outboxes.insert(account, (ticket, outbox.clone()));
        }
        live
    }

    /// Ends every session of `account` (a ban, `docs/spec/connection/sessions.md` §7a): a key waiting for its handshake
    /// stops working, a move waiting on its target channel is forgotten, a session on the character screen or in the
    /// world has its connection closed (it enters the world no more; in the world it leaves with its final save, as on
    /// any disconnect, on whatever shard it plays), and a session leaving has its channel move cancelled. Returns
    /// whether the account had a session that was not already leaving.
    pub fn end_account(&self, account: AccountId, now: Instant) -> bool {
        let (ended, outbox) = {
            let mut inner = self.inner();
            inner.forget_lapsed(now);
            let Some(session) = inner.by_account.get_mut(&account) else {
                return false;
            };
            match &mut session.state {
                SessionState::Issued { .. } | SessionState::Moving { .. } => {
                    inner.forget(account, now);
                    (true, None)
                }
                SessionState::ChoosingCharacter { .. } => {
                    session.ended = true;
                    (true, inner.outboxes.remove(&account))
                }
                SessionState::InWorld { moving_to, .. } => {
                    *moving_to = None;
                    session.ended = true;
                    (true, inner.outboxes.remove(&account))
                }
                SessionState::Leaving { moving_to, .. } => {
                    *moving_to = None;
                    session.ended = true;
                    (false, None)
                }
            }
        };
        // Closed outside the lock: what is queued is still sent, then the connection ends with its output.
        if let Some((_, outbox)) = outbox {
            outbox.close();
        }
        // A target channel waiting for a move goes on, and finds none.
        self.left.notify_waiters();
        ended
    }

    /// The session of an account, if any.
    #[must_use]
    pub fn get(&self, account: AccountId) -> Option<Session> {
        self.inner().by_account.get(&account).cloned()
    }

    /// How many sessions are on `channel`.
    #[must_use]
    pub fn on_channel(&self, channel: ChannelId) -> usize {
        self.inner().on_channel.get(&channel).copied().unwrap_or(0)
    }
}

/// Whether a session in `state` keeps its account from signing in again at `now`: it is on a channel, or leaving or
/// moving and that has not lapsed.
fn holds_account(state: SessionState, now: Instant) -> bool {
    !matches!(state, SessionState::Issued { .. }) && !state.lapsed(now)
}

/// A session a channel connection claimed, held until the connection ends: dropping it ends the session, however the
/// connection ends (its end, an error, a panic in the character screen or the world, the shutdown cancelling it), or,
/// when the world took the character, tells the world and leaves the session *leaving* until the world completes the
/// exit. Made by [`Sessions::hold`].
pub struct SessionGuard<'a> {
    sessions: Arc<Sessions>,
    world: &'a dyn WorldGate,
    account: AccountId,
    ticket: Ticket,
    channel: ChannelId,
    /// The character the world took and its link, so its exit is sent exactly when it took one.
    in_world: Option<(CharacterId, LinkId)>,
}

impl SessionGuard<'_> {
    /// The issuance held.
    #[must_use]
    pub const fn ticket(&self) -> Ticket {
        self.ticket
    }

    /// The channel the session is on.
    #[must_use]
    pub const fn channel(&self) -> ChannelId {
        self.channel
    }

    /// Records that the world took `character` (its `enter` returned `link`): the end of the connection tells it.
    pub const fn entered_world(&mut self, character: CharacterId, link: LinkId) {
        self.in_world = Some((character, link));
    }
}

impl Drop for SessionGuard<'_> {
    fn drop(&mut self) {
        if let Some((character, link)) = self.in_world.take()
            && self.sessions.start_leaving(self.account, self.ticket, Instant::now())
        {
            let exit = WorldExit {
                account: self.account,
                character,
                channel: self.channel,
                link,
            };
            let done = ExitCompletion::new(Arc::clone(&self.sessions), self.account, self.ticket);
            let world = self.world;
            // Contained always, also while the connection's task unwinds from a panic of its own: a second panic
            // escaping a destructor during unwinding aborts the process. A completion dropped by the panic completes,
            // so the session does not stay leaving.
            if catch_unwind(AssertUnwindSafe(|| world.leave(exit, done))).is_err() {
                tracing::error!(account = %self.account, %character, "the world panicked on a character's exit");
            }
            return;
        }
        // Not in the world: the registry never keeps an account online that no connection holds.
        self.sessions.release(self.account, self.ticket);
    }
}

impl Inner {
    /// Queues the bound of a session that starts leaving, keeping `leaving` in deadline order: two connections can
    /// take their leaving time before the lock in one order and queue in the other. The place is found from the back,
    /// where a new bound nearly always goes, so this costs one comparison or a few.
    fn push_leaving(&mut self, until: Instant, account: AccountId, ticket: Ticket) {
        let at = self
            .leaving
            .iter()
            .rposition(|&(deadline, ..)| deadline <= until)
            .map_or(0, |before| before + 1);
        self.leaving.insert(at, (until, account, ticket));
    }

    /// Drops sessions whose state ended by itself (a key expired before a handshake took it, a wait for the world
    /// gave up, a move was not taken), oldest first.
    fn forget_lapsed(&mut self, now: Instant) {
        while let Some(&(deadline, account, ticket)) = self.expiring.front() {
            if now < deadline {
                break;
            }
            self.expiring.pop_front();
            self.forget_if_lapsed(account, ticket, now);
        }
        self.expire_leaving(now);
    }

    /// Drops the leaving sessions whose wait lapsed at `now`. Returns the next leaving bound, if any, and whether a
    /// session was dropped.
    fn expire_leaving(&mut self, now: Instant) -> (Option<Instant>, bool) {
        let mut forgot = false;
        while let Some(&(deadline, account, ticket)) = self.leaving.front() {
            if now < deadline {
                return (Some(deadline), forgot);
            }
            self.leaving.pop_front();
            forgot |= self.forget_if_lapsed(account, ticket, now);
        }
        (None, forgot)
    }

    /// Drops the session of `ticket` if its state ended by itself at `now`; returns whether it did.
    fn forget_if_lapsed(&mut self, account: AccountId, ticket: Ticket, now: Instant) -> bool {
        let lapsed = self
            .by_account
            .get(&account)
            .is_some_and(|session| session.ticket == ticket && session.state.lapsed(now));
        if lapsed {
            self.forget(account, now);
        }
        lapsed
    }

    /// Removes the account's session, which is off every channel; logs a wait for the world that gave up.
    fn forget(&mut self, account: AccountId, now: Instant) {
        let Some(session) = self.by_account.remove(&account) else {
            return;
        };
        self.by_key.remove(&session.ticket.key);
        self.outboxes.remove(&account);
        if let SessionState::Leaving { character, until, .. } = session.state
            && now >= until
        {
            tracing::error!(%account, %character, "the world did not complete a character's exit in time");
        }
    }

    fn leave_channel(&mut self, channel: ChannelId) {
        if let Some(count) = self.on_channel.get_mut(&channel) {
            *count = count.saturating_sub(1);
            if *count == 0 {
                self.on_channel.remove(&channel);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    //! The order of the leaving queue is internal: what it guarantees is tested here, on the queue itself.

    use super::{Inner, Session, SessionState, Ticket};
    use crate::sessions::LoginMethod;
    use ids::{AccountId, CharacterId};
    use persistence::LoginName;
    use proto::Region;
    use proto::channel::SessionKey;
    use std::num::NonZeroU64;
    use std::time::Duration;
    use tokio::time::Instant;

    /// Puts account `n` in the registry, leaving until `until`, and queues its bound.
    fn leaving(inner: &mut Inner, n: u32, until: Instant) -> AccountId {
        let account = AccountId::new(u64::from(n));
        let ticket = Ticket {
            key: SessionKey::new(n).unwrap(),
            issuance: NonZeroU64::new(u64::from(n)).unwrap(),
        };
        inner.by_key.insert(ticket.key, account);
        inner.by_account.insert(
            account,
            Session {
                account,
                login: LoginName::new("player").unwrap(),
                ticket,
                method: LoginMethod::Password,
                region: Region::English,
                state: SessionState::Leaving {
                    character: CharacterId::new(1),
                    until,
                    moving_to: None,
                },
                entry: 1,
                ended: false,
            },
        );
        inner.push_leaving(until, account, ticket);
        account
    }

    /// Council round 3 of Phase 2: the watch over leaving sessions took insertion order for deadline order, but two
    /// connections can take their leaving time before the lock in one order and queue in the other; a later bound at
    /// the front then hid an earlier one until the later lapsed. The queue is kept in deadline order whatever the
    /// order of insertion.
    #[test]
    fn leaving_bounds_queued_out_of_order_lapse_in_deadline_order() {
        let mut inner = Inner::default();
        let start = Instant::now();
        let at = |ms| start + Duration::from_millis(ms);
        let late = leaving(&mut inner, 1, at(30));
        let early = leaving(&mut inner, 2, at(10));
        let middle = leaving(&mut inner, 3, at(20));
        let tied = leaving(&mut inner, 4, at(30));

        assert_eq!(inner.expire_leaving(at(5)), (Some(at(10)), false));
        assert_eq!(inner.expire_leaving(at(10)), (Some(at(20)), true));
        assert!(!inner.by_account.contains_key(&early));
        assert!(inner.by_account.contains_key(&middle));
        assert_eq!(inner.expire_leaving(at(25)), (Some(at(30)), true));
        assert!(!inner.by_account.contains_key(&middle));
        assert!(inner.by_account.contains_key(&late) && inner.by_account.contains_key(&tied));
        assert_eq!(inner.expire_leaving(at(30)), (None, true));
        assert!(inner.by_account.is_empty() && inner.by_key.is_empty());
    }
}
