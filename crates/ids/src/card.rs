//! Buff cards.

use core::fmt;

/// The number of a buff card (`Card.dat`), as the client and the content know it. The client's cards are numbered
/// 0 to 4,462 (`docs/plan/phase-4.md`, Sources).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CardId(u16);

impl CardId {
    /// The ID of its number.
    #[must_use]
    pub const fn new(number: u16) -> Self {
        Self(number)
    }

    /// The ID's number.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl From<u16> for CardId {
    fn from(number: u16) -> Self {
        Self(number)
    }
}

impl From<CardId> for u16 {
    fn from(id: CardId) -> Self {
        id.0
    }
}

impl fmt::Display for CardId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
