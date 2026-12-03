//! Character slots.

use core::fmt;

/// The slot of a character on its account's character selection screen, counted from 0.
///
/// Any number the client sends: how many slots an account has is a game rule, checked where characters are made.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CharacterSlot(u8);

impl CharacterSlot {
    /// The ID of its number.
    #[must_use]
    pub const fn new(number: u8) -> Self {
        Self(number)
    }

    /// The ID's number.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl From<u8> for CharacterSlot {
    fn from(number: u8) -> Self {
        Self(number)
    }
}

impl From<CharacterSlot> for u8 {
    fn from(id: CharacterSlot) -> Self {
        id.0
    }
}

impl fmt::Display for CharacterSlot {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
