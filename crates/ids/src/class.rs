//! Character classes, by the game's codes.

use crate::appearance::UnknownCode;

/// A character's class.
///
/// Source: reference server, class enum; the codes are the client's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    /// `0`: every new character but a martial artist starts as one.
    Adventurer,
    /// `1`.
    Swordsman,
    /// `2`.
    Archer,
    /// `3`.
    Mage,
    /// `4`: created at a high level, from its own creation packet.
    MartialArtist,
}

impl Class {
    /// The game's code.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Adventurer => 0,
            Self::Swordsman => 1,
            Self::Archer => 2,
            Self::Mage => 3,
            Self::MartialArtist => 4,
        }
    }

    /// The class of a game code.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        Some(match code {
            0 => Self::Adventurer,
            1 => Self::Swordsman,
            2 => Self::Archer,
            3 => Self::Mage,
            4 => Self::MartialArtist,
            _ => return None,
        })
    }
}

impl From<Class> for u8 {
    fn from(class: Class) -> Self {
        class.code()
    }
}

impl TryFrom<u8> for Class {
    type Error = UnknownCode;

    fn try_from(code: u8) -> Result<Self, Self::Error> {
        Self::from_code(code).ok_or(UnknownCode(code))
    }
}
