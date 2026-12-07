//! The errors of the repositories, the database and the credential hasher.

use std::fmt;

/// The database failed: connecting, a query, or a migration. Opaque on purpose: callers log it and refuse the
/// request; nothing recovers from its details. The `sqlx` error is its [`source`](std::error::Error::source).
#[derive(Debug)]
pub struct DatabaseError {
    context: &'static str,
    source: Box<dyn std::error::Error + Send + Sync>,
}

impl DatabaseError {
    pub(crate) fn new(context: &'static str, source: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self {
            context,
            source: source.into(),
        }
    }
}

impl fmt::Display for DatabaseError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "database error while {}", self.context)
    }
}

impl std::error::Error for DatabaseError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&*self.source)
    }
}

/// A repository call failed.
#[derive(Debug)]
pub enum RepoError {
    /// The database failed.
    Database(DatabaseError),
    /// A stored row breaks an invariant of its type (a value out of range, an unknown enum code, unreadable `jsonb`).
    /// Names the table and column. The migrations' `CHECK` constraints make this a bug or a hand-edited row.
    Corrupt {
        /// `table.column` of the bad value.
        column: &'static str,
    },
    /// A value to write does not fit its column (an unsigned 64-bit value above `i64::MAX`, a non-finite dignity).
    /// Names `table.column` (or `table.column.field` inside `jsonb`).
    Unstorable {
        /// `table.column` of the value.
        column: &'static str,
    },
    /// The referenced account does not exist.
    UnknownAccount,
    /// A launcher token with this code already exists (whatever its account or state): the code's digest is the
    /// key of the tokens. Codes are drawn at random, so this means a bug or a code issued twice by hand.
    LauncherCodeTaken,
}

impl fmt::Display for RepoError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Database(e) => e.fmt(f),
            Self::Corrupt { column } => write!(f, "stored value of {column} is invalid"),
            Self::Unstorable { column } => write!(f, "value for {column} does not fit the column"),
            Self::UnknownAccount => f.write_str("no such account"),
            Self::LauncherCodeTaken => f.write_str("a launcher token with this code exists"),
        }
    }
}

impl std::error::Error for RepoError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Database(e) => Some(e),
            Self::Corrupt { .. } | Self::Unstorable { .. } | Self::UnknownAccount | Self::LauncherCodeTaken => None,
        }
    }
}

impl From<DatabaseError> for RepoError {
    fn from(e: DatabaseError) -> Self {
        Self::Database(e)
    }
}

/// Creating an account failed.
#[derive(Debug)]
pub enum CreateAccountError {
    /// Another account has this login name, compared without case.
    LoginTaken,
    /// The repository failed.
    Repo(RepoError),
}

impl fmt::Display for CreateAccountError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LoginTaken => f.write_str("the login name is taken"),
            Self::Repo(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for CreateAccountError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::LoginTaken => None,
            Self::Repo(e) => Some(e),
        }
    }
}

impl From<RepoError> for CreateAccountError {
    fn from(e: RepoError) -> Self {
        Self::Repo(e)
    }
}

/// Creating a character failed. The flow answers each case differently (`docs/spec/characters/data.md`), so they are
/// distinct.
#[derive(Debug)]
pub enum CreateCharacterError {
    /// The account already has a live character in this slot. Checked before the name.
    SlotTaken,
    /// A live character of any account has this name, compared without case.
    NameTaken,
    /// The repository failed (including [`RepoError::UnknownAccount`]).
    Repo(RepoError),
}

impl fmt::Display for CreateCharacterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::SlotTaken => f.write_str("the character slot is taken"),
            Self::NameTaken => f.write_str("the character name is taken"),
            Self::Repo(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for CreateCharacterError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::SlotTaken | Self::NameTaken => None,
            Self::Repo(e) => Some(e),
        }
    }
}

impl From<RepoError> for CreateCharacterError {
    fn from(e: RepoError) -> Self {
        Self::Repo(e)
    }
}

/// Replacing the characters of an account's slots failed ([`crate::CharacterRepository::replace_characters`]).
/// Nothing was written.
#[derive(Debug)]
pub enum ReplaceCharactersError {
    /// The new account's login name is taken, compared without case.
    LoginTaken,
    /// Two of the characters are for one slot.
    SlotTwice,
    /// A name is taken by a live character that stays (of any account, outside the replaced slots), or two of the
    /// characters have one name, compared without case.
    NameTaken,
    /// The repository failed (including [`RepoError::UnknownAccount`] and [`RepoError::Unstorable`]).
    Repo(RepoError),
}

impl fmt::Display for ReplaceCharactersError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::LoginTaken => f.write_str("the login name is taken"),
            Self::SlotTwice => f.write_str("two characters are for one slot"),
            Self::NameTaken => f.write_str("a character name is taken"),
            Self::Repo(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for ReplaceCharactersError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::LoginTaken | Self::SlotTwice | Self::NameTaken => None,
            Self::Repo(e) => Some(e),
        }
    }
}

impl From<RepoError> for ReplaceCharactersError {
    fn from(e: RepoError) -> Self {
        Self::Repo(e)
    }
}

/// Saving a character failed. The save worker answers each case differently: a stale save is done (a newer one is
/// stored), a missing character is given up, a repository failure is retried.
#[derive(Debug)]
pub enum SaveCharacterError {
    /// The stored save version is the same as the one given or newer: a later save already landed, and this one is
    /// dropped (plan §9). Nothing was written.
    Stale,
    /// No live character has this ID (never created, or deleted).
    UnknownCharacter,
    /// The repository failed, or a value does not fit its column ([`RepoError::Unstorable`]).
    Repo(RepoError),
}

impl fmt::Display for SaveCharacterError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stale => f.write_str("a save with the same or a newer version is stored"),
            Self::UnknownCharacter => f.write_str("no such character"),
            Self::Repo(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for SaveCharacterError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Stale | Self::UnknownCharacter => None,
            Self::Repo(e) => Some(e),
        }
    }
}

impl From<RepoError> for SaveCharacterError {
    fn from(e: RepoError) -> Self {
        Self::Repo(e)
    }
}

/// A joint save of two characters failed ([`crate::CharacterRepository::save_characters`]): nothing of either was
/// written. The index names the part (0 or 1) as given.
#[derive(Debug)]
pub enum SaveJointError {
    /// The stored save version of that part's character is the same as the one given or newer.
    Stale(usize),
    /// No live character has that part's ID.
    UnknownCharacter(usize),
    /// The repository failed, or a value does not fit its column ([`RepoError::Unstorable`]).
    Repo(RepoError),
}

impl fmt::Display for SaveJointError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Stale(part) => write!(f, "part {part}: a save with the same or a newer version is stored"),
            Self::UnknownCharacter(part) => write!(f, "part {part}: no such character"),
            Self::Repo(e) => e.fmt(f),
        }
    }
}

impl std::error::Error for SaveJointError {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        match self {
            Self::Stale(_) | Self::UnknownCharacter(_) => None,
            Self::Repo(e) => Some(e),
        }
    }
}

impl From<RepoError> for SaveJointError {
    fn from(e: RepoError) -> Self {
        Self::Repo(e)
    }
}

impl SaveJointError {
    /// The error of part `part` as a single save's.
    pub(crate) fn of_part(part: usize, error: SaveCharacterError) -> Self {
        match error {
            SaveCharacterError::Stale => Self::Stale(part),
            SaveCharacterError::UnknownCharacter => Self::UnknownCharacter(part),
            SaveCharacterError::Repo(e) => Self::Repo(e),
        }
    }
}

/// Hashing or checking a credential failed. A wrong password is not an error: verification returns `false`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CredentialError {
    /// The stored hash is not an argon2id PHC string this crate can read.
    MalformedHash,
    /// The hasher's parameters are invalid ([`HasherConfig`](crate::HasherConfig)).
    InvalidParams,
    /// The operating system's random generator failed while making a salt.
    Salt,
    /// The blocking task running the hash panicked or was cancelled because the runtime is shutting down.
    Interrupted,
}

impl fmt::Display for CredentialError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::MalformedHash => "the stored password hash is malformed",
            Self::InvalidParams => "invalid argon2 parameters",
            Self::Salt => "the system random generator failed",
            Self::Interrupted => "the password hashing task was interrupted",
        })
    }
}

impl std::error::Error for CredentialError {}
