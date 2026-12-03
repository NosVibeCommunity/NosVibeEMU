//! The session registry: at most one session per account, across the login and every channel.
//!
//! A session is born when the login succeeds: it gets a random session key, which the server list hands to the client
//! and the channel handshake must present. It then moves through the states of plan §3:
//!
//! ```text
//!   login ok           handshake ok                game_start                  connection ends
//! ──────────► Issued ──────────────► ChoosingCharacter ──────────► InWorld ─────────────────────► (gone)
//!               │ expires, or a new login replaces it
//!               ▼
//!             (gone)
//! ```
//!
//! *Authenticating* is the login and the handshake themselves (no entry yet, or `Issued`); *leaving* is the removal.
//! A new login of the account replaces an `Issued` session (the client went back to the server list) and is refused
//! while the account is on a channel, as the reference server's session service does (`docs/spec/connection/
//! sessions.md`). All transitions happen under one lock, so two logins of one account at once cannot both win.
//!
//! Each issuance is a [`Ticket`]: the key and a number no other issuance gets. A handshake claims, and a connection
//! releases, by ticket, never by key alone: a key comes free again when its session expires or is replaced, and a
//! handshake that authenticated against the old session must not take the new one.

use crate::world::{WorldExit, WorldGate};
use ids::{AccountId, ChannelId, CharacterId};
use persistence::LoginName;
use proto::Region;
use proto::channel::SessionKey;
use std::collections::{HashMap, VecDeque};
use std::num::NonZeroU64;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::{Mutex, MutexGuard, PoisonError};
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
    },
}

impl SessionState {
    /// The channel the session is on, if it is on one.
    #[must_use]
    pub const fn channel(self) -> Option<ChannelId> {
        match self {
            Self::Issued { .. } => None,
            Self::ChoosingCharacter { channel } | Self::InWorld { channel, .. } => Some(channel),
        }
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

/// Why a handshake cannot take its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimError {
    /// No session of this issuance waits for a handshake (expired, replaced, or already taken).
    NoSession,
    /// The channel has as many sessions as its capacity.
    ChannelFull,
}

/// The registry. One per server; every login and channel task shares it.
#[derive(Debug, Default)]
pub struct Sessions {
    inner: Mutex<Inner>,
}

#[derive(Debug, Default)]
struct Inner {
    by_account: HashMap<AccountId, Session>,
    by_key: HashMap<SessionKey, AccountId>,
    on_channel: HashMap<ChannelId, usize>,
    /// The number of the last issuance.
    issued: u64,
    /// Every issuance in the order it was made, with its expiry. Keys all live as long, so this is (nearly) the order
    /// in which they expire, and the sweep pops only expired entries from the front: its cost follows the sessions
    /// that expire, not everyone online. An entry whose account has moved on (claimed, replaced, released) is
    /// skipped. Callers compute `expires` before taking the lock, so neighbours can be out of order by the time
    /// between two logins; `pending` and `claim` still check `expires` themselves, so a late sweep is harmless.
    expiring: VecDeque<(Instant, AccountId, Ticket)>,
}

impl Sessions {
    /// An empty registry.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    fn inner(&self) -> MutexGuard<'_, Inner> {
        // Every method leaves the maps consistent before anything that could panic.
        self.inner.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Starts a session with `key` for an account that just signed in, replacing a session of it that still waits for
    /// its handshake. Returns the session's ticket.
    ///
    /// # Errors
    /// [`IssueError::AlreadyConnected`] when the account is on a channel; [`IssueError::KeyInUse`] when any session
    /// has the key, including the one this login replaces (the caller draws another: a handshake that read the old
    /// session must never find the new one under the same key).
    pub fn issue(&self, login: SignedIn, key: SessionKey, now: Instant) -> Result<Ticket, IssueError> {
        let mut inner = self.inner();
        inner.forget_expired(now);
        let old_key = match inner.by_account.get(&login.account) {
            Some(old) if old.state.channel().is_some() => return Err(IssueError::AlreadyConnected),
            Some(old) => Some(old.ticket.key),
            None => None,
        };
        if let Some(&holder) = inner.by_key.get(&key) {
            // The sweep pops in issue order, so an expired session can wait behind a live one for a moment (see
            // `expiring`); its key is free all the same.
            let expired = inner.by_account.get(&holder).is_some_and(|session| {
                session.ticket.key == key && matches!(session.state, SessionState::Issued { expires } if now >= expires)
            });
            if !expired || holder == login.account {
                return Err(IssueError::KeyInUse);
            }
            inner.by_account.remove(&holder);
            inner.by_key.remove(&key);
        }
        if let Some(old_key) = old_key {
            inner.by_key.remove(&old_key);
        }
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
            },
        );
        Ok(ticket)
    }

    /// Whether the account is on a channel.
    #[must_use]
    pub fn is_on_channel(&self, account: AccountId) -> bool {
        self.inner()
            .by_account
            .get(&account)
            .is_some_and(|s| s.state.channel().is_some())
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

    /// Records that the session's character was handed over to the world. Returns `false` (and changes nothing)
    /// when the session of this ticket is not on the character screen.
    pub fn enter_world(&self, account: AccountId, ticket: Ticket, character: CharacterId) -> bool {
        let mut inner = self.inner();
        let Some(session) = inner.by_account.get_mut(&account) else {
            return false;
        };
        match session.state {
            SessionState::ChoosingCharacter { channel } if session.ticket == ticket => {
                session.state = SessionState::InWorld { channel, character };
                true
            }
            _ => false,
        }
    }

    /// Ends the session of `account` with this ticket (the connection that holds it has ended). A newer session of
    /// the account stays.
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
        if let Some(channel) = channel {
            inner.leave_channel(channel);
        }
    }

    /// Holds `claimed`, a session [`Sessions::claim`] just moved onto a channel, until the guard is dropped; the
    /// world hears of the end through `world`. `None` when the session is not on a channel.
    #[must_use]
    pub fn hold<'a>(&'a self, claimed: &Session, world: &'a dyn WorldGate) -> Option<SessionGuard<'a>> {
        Some(SessionGuard {
            sessions: self,
            world,
            account: claimed.account,
            ticket: claimed.ticket,
            channel: claimed.state.channel()?,
            in_world: None,
        })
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

/// A session a channel connection claimed, held until the connection ends: dropping it ends the session, however the
/// connection ends (its end, an error, a panic in the character screen or the world, the shutdown cancelling it), and
/// first tells the world when it took the character. Made by [`Sessions::hold`].
pub struct SessionGuard<'a> {
    sessions: &'a Sessions,
    world: &'a dyn WorldGate,
    account: AccountId,
    ticket: Ticket,
    channel: ChannelId,
    /// The character the world took, so its exit is sent exactly when it took one.
    in_world: Option<CharacterId>,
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

    /// Records that the world took `character` (its `enter` returned): the end of the connection tells it.
    pub const fn entered_world(&mut self, character: CharacterId) {
        self.in_world = Some(character);
    }
}

impl Drop for SessionGuard<'_> {
    fn drop(&mut self) {
        if let Some(character) = self.in_world.take() {
            let exit = WorldExit {
                account: self.account,
                character,
                channel: self.channel,
            };
            let world = self.world;
            // Contained always, also while the connection's task unwinds from a panic of its own: a second panic
            // escaping a destructor during unwinding aborts the process.
            if catch_unwind(AssertUnwindSafe(|| world.leave(exit))).is_err() {
                tracing::error!(account = %self.account, %character, "the world panicked on a character's exit");
            }
        }
        // Whatever the world did: the registry never keeps an account online that no connection holds.
        self.sessions.release(self.account, self.ticket);
    }
}

impl Inner {
    /// Drops sessions whose key expired before a handshake took them, oldest issuance first.
    fn forget_expired(&mut self, now: Instant) {
        while let Some(&(expires, account, ticket)) = self.expiring.front() {
            if now < expires {
                break;
            }
            self.expiring.pop_front();
            let still_waiting = self.by_account.get(&account).is_some_and(|session| {
                session.ticket == ticket && matches!(session.state, SessionState::Issued { .. })
            });
            if still_waiting {
                self.by_account.remove(&account);
                self.by_key.remove(&ticket.key);
            }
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
