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

use ids::{AccountId, ChannelId, CharacterId};
use persistence::LoginName;
use proto::Region;
use proto::channel::SessionKey;
use std::collections::HashMap;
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

/// A session as the registry keeps it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
    /// The account.
    pub account: AccountId,
    /// Its login name, which the handshake's account line must repeat.
    pub login: LoginName,
    /// Its key.
    pub key: SessionKey,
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
    /// Another session has this key.
    KeyInUse,
}

/// Why a handshake cannot take its session.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ClaimError {
    /// No session waits for a handshake with this key (unknown, expired, replaced, or already taken).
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
    /// its handshake.
    ///
    /// # Errors
    /// [`IssueError::AlreadyConnected`] when the account is on a channel; [`IssueError::KeyInUse`] when another
    /// session has the key (the caller draws another).
    pub fn issue(&self, login: SignedIn, key: SessionKey, now: Instant) -> Result<(), IssueError> {
        let mut inner = self.inner();
        inner.forget_expired(now);
        let old_key = match inner.by_account.get(&login.account) {
            Some(old) if old.state.channel().is_some() => return Err(IssueError::AlreadyConnected),
            Some(old) => Some(old.key),
            None => None,
        };
        if inner.by_key.get(&key).is_some_and(|holder| *holder != login.account) {
            return Err(IssueError::KeyInUse);
        }
        if let Some(old_key) = old_key {
            inner.by_key.remove(&old_key);
        }
        inner.by_key.insert(key, login.account);
        inner.by_account.insert(
            login.account,
            Session {
                account: login.account,
                login: login.login,
                key,
                method: login.method,
                region: login.region,
                state: SessionState::Issued { expires: login.expires },
            },
        );
        Ok(())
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

    /// Moves the session of `key` onto `channel`, if it still waits for its handshake and the channel has room
    /// (`bypass_capacity` lets moderators in anyway). Of two handshakes with one key, one wins.
    ///
    /// # Errors
    /// [`ClaimError`] when the session cannot be taken.
    pub fn claim(
        &self,
        key: SessionKey,
        channel: ChannelId,
        capacity: usize,
        bypass_capacity: bool,
        now: Instant,
    ) -> Result<Session, ClaimError> {
        let mut inner = self.inner();
        let account = *inner.by_key.get(&key).ok_or(ClaimError::NoSession)?;
        let load = inner.on_channel.get(&channel).copied().unwrap_or(0);
        let session = inner.by_account.get_mut(&account).ok_or(ClaimError::NoSession)?;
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
    /// when the session is not on the character screen under this key.
    pub fn enter_world(&self, account: AccountId, key: SessionKey, character: CharacterId) -> bool {
        let mut inner = self.inner();
        let Some(session) = inner.by_account.get_mut(&account) else {
            return false;
        };
        match session.state {
            SessionState::ChoosingCharacter { channel } if session.key == key => {
                session.state = SessionState::InWorld { channel, character };
                true
            }
            _ => false,
        }
    }

    /// Ends the session of `account` with this key (the connection that holds it has ended). A newer session of the
    /// account, with another key, stays.
    pub fn release(&self, account: AccountId, key: SessionKey) {
        let mut inner = self.inner();
        let Some(session) = inner.by_account.get(&account) else {
            return;
        };
        if session.key != key {
            return;
        }
        let channel = session.state.channel();
        inner.by_account.remove(&account);
        inner.by_key.remove(&key);
        if let Some(channel) = channel {
            inner.leave_channel(channel);
        }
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

impl Inner {
    /// Drops sessions whose key expired before a handshake took them.
    fn forget_expired(&mut self, now: Instant) {
        let by_key = &mut self.by_key;
        self.by_account.retain(|_, session| match session.state {
            SessionState::Issued { expires } if now >= expires => {
                by_key.remove(&session.key);
                false
            }
            _ => true,
        });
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
