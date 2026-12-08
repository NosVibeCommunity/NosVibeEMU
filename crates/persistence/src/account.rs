//! Accounts and their bans (`docs/spec/characters/data.md`, "Account").

use crate::credential::PasswordHash;
use crate::time::Timestamp;
use ids::AccountId;
use std::fmt;

/// The name an account logs in with: 1 to [`LoginName::MAX_LEN`] printable ASCII characters, no spaces and no `^`.
///
/// The channel handshake reads the name as the first word of a channel line, where `^` separates words like a space
/// (`docs/spec/connection/sessions.md` §3): a name with one could sign in but never enter a channel.
///
/// Login names are unique without case (`Admin` cannot be created next to `admin`), but a login matches only the exact
/// spelling, as in the reference server's account lookup.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct LoginName(Box<str>);

impl LoginName {
    /// Longest login name in bytes.
    pub const MAX_LEN: usize = 32;

    /// Checks `name`.
    ///
    /// # Errors
    /// [`LoginNameError`] when it is empty, too long, or has a character outside `!`..=`~` or a `^`.
    pub fn new(name: &str) -> Result<Self, LoginNameError> {
        if name.is_empty() {
            return Err(LoginNameError::Empty);
        }
        if name.len() > Self::MAX_LEN {
            return Err(LoginNameError::TooLong);
        }
        if !name.bytes().all(|b| b.is_ascii_graphic() && b != b'^') {
            return Err(LoginNameError::InvalidCharacter);
        }
        Ok(Self(name.into()))
    }

    /// The name.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for LoginName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a login name was refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LoginNameError {
    /// The name is empty.
    Empty,
    /// The name is longer than [`LoginName::MAX_LEN`] bytes.
    TooLong,
    /// The name has a character that is not printable ASCII, a space, or a `^`.
    InvalidCharacter,
}

impl fmt::Display for LoginNameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "the login name is empty",
            Self::TooLong => "the login name is too long",
            Self::InvalidCharacter => "the login name has a space, a `^` or a character other than printable ASCII",
        })
    }
}

impl std::error::Error for LoginNameError {}

/// What an account may do beyond playing. Ordered: each role has the rights of the ones below it.
///
/// Stored as a `smallint` code with gaps, so a role can be added between two others later.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Role {
    /// A player.
    Player,
    /// Moderates chat; no game-master commands.
    Moderator,
    /// A game master on probation: some game-master rights, still under the player's name rules for new characters
    /// except their length (reference server: character creation, "controlled game master").
    TrialGameMaster,
    /// A game master.
    GameMaster,
    /// Runs the server.
    Administrator,
}

impl Role {
    /// The stored code.
    #[must_use]
    pub const fn code(self) -> i16 {
        match self {
            Self::Player => 0,
            Self::Moderator => 10,
            Self::TrialGameMaster => 20,
            Self::GameMaster => 30,
            Self::Administrator => 40,
        }
    }

    /// The role of a stored code.
    #[must_use]
    pub const fn from_code(code: i16) -> Option<Self> {
        Some(match code {
            0 => Self::Player,
            10 => Self::Moderator,
            20 => Self::TrialGameMaster,
            30 => Self::GameMaster,
            40 => Self::Administrator,
            _ => return None,
        })
    }
}

/// Whether an account may log in at all, apart from bans.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AccountStatus {
    /// May log in.
    Active,
    /// Registered but not confirmed yet; login is refused (reference server: "can't connect").
    Unconfirmed,
    /// Closed for good; login is refused (reference server: "can't connect").
    Closed,
}

impl AccountStatus {
    /// The stored code.
    #[must_use]
    pub const fn code(self) -> i16 {
        match self {
            Self::Active => 0,
            Self::Unconfirmed => 1,
            Self::Closed => 2,
        }
    }

    /// The status of a stored code.
    #[must_use]
    pub const fn from_code(code: i16) -> Option<Self> {
        Some(match code {
            0 => Self::Active,
            1 => Self::Unconfirmed,
            2 => Self::Closed,
            _ => return None,
        })
    }
}

/// A stored account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Account {
    /// Its ID.
    pub id: AccountId,
    /// The name it logs in with.
    pub login: LoginName,
    /// Its credential.
    pub credential: PasswordHash,
    /// What it may do.
    pub role: Role,
    /// Whether it may log in.
    pub status: AccountStatus,
}

/// An account to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewAccount {
    /// The name it logs in with; unique without case.
    pub login: LoginName,
    /// Its credential, from [`CredentialHasher::hash`](crate::CredentialHasher::hash).
    pub credential: PasswordHash,
    /// What it may do.
    pub role: Role,
    /// Whether it may log in.
    pub status: AccountStatus,
}

/// A ban of an account. Active from `starts_at` until `ends_at` (never ends when `None`) unless lifted earlier.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Ban {
    /// The banned account.
    pub account: AccountId,
    /// Why, as the staff member wrote it.
    pub reason: String,
    /// Who banned it (a staff member's name, or the system).
    pub issued_by: String,
    /// When it starts.
    pub starts_at: Timestamp,
    /// When it ends; `None` is permanent.
    pub ends_at: Option<Timestamp>,
}

impl Ban {
    /// Whether the ban is in force at `now`, if it has not been lifted: started, and not ended (the end is exclusive).
    #[must_use]
    pub fn in_force_at(&self, now: Timestamp) -> bool {
        self.starts_at <= now && self.ends_at.is_none_or(|end| now < end)
    }
}

/// A ban to add: the same fields as [`Ban`].
pub type NewBan = Ban;

/// A ban as the account's history shows it (`account.bans`): the ban, and when and why it was lifted early, if it was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BanRecord {
    /// The ban.
    pub ban: Ban,
    /// When a staff member lifted it, and why; `None` while it was not lifted.
    pub lifted: Option<(Timestamp, String)>,
}

/// The most bans [`crate::AccountRepository::bans`] answers: the newest.
pub const BAN_HISTORY: usize = 20;
