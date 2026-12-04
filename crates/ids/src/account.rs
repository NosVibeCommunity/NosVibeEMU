//! [`AccountId`]: the identity of an account.

use core::fmt;

/// An account, as numbered by the database that stores it.
///
/// The database assigns account IDs (an identity column), so they are always positive; `0` never names a stored
/// account. An account owns up to four characters and its bans; sessions refer to it by this ID once logged in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct AccountId(u64);

impl AccountId {
    /// The ID with this number.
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

impl fmt::Display for AccountId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}
