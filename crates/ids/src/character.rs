//! [`CharacterId`]: the identity of a player character.

use core::fmt;

/// A player character, as numbered by the database that stores it.
///
/// The database assigns character IDs (an identity column), so they are always positive and never reused, even after
/// the character is deleted; `0` never names a stored character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CharacterId(u64);

impl CharacterId {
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

impl From<u64> for CharacterId {
    fn from(raw: u64) -> Self {
        Self(raw)
    }
}

impl From<CharacterId> for u64 {
    fn from(id: CharacterId) -> Self {
        id.0
    }
}

impl fmt::Display for CharacterId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}
