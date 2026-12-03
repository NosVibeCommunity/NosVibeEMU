//! How a character looks: gender, hair style and hair colour, by the game's codes.
//!
//! The codes are the client's: packets carry them and the database stores them, so they never change.

use core::fmt;

/// A code the game does not define for the type it was read as.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct UnknownCode(pub u8);

impl fmt::Display for UnknownCode {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown game code {}", self.0)
    }
}

impl core::error::Error for UnknownCode {}

/// A character's gender.
///
/// Source: reference server, gender enum. It also has `2` (unisex), which only items use; a character is never
/// unisex (`docs/spec/connection/packets.md`, open question 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Gender {
    /// `0`.
    Male,
    /// `1`.
    Female,
}

impl Gender {
    /// The game's code.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Male => 0,
            Self::Female => 1,
        }
    }

    /// The gender of a game code.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            0 => Some(Self::Male),
            1 => Some(Self::Female),
            _ => None,
        }
    }
}

impl From<Gender> for u8 {
    fn from(gender: Gender) -> Self {
        gender.code()
    }
}

impl TryFrom<u8> for Gender {
    type Error = UnknownCode;

    fn try_from(code: u8) -> Result<Self, Self::Error> {
        Self::from_code(code).ok_or(UnknownCode(code))
    }
}

/// A character's hair style: the game's code.
///
/// Any code is kept: the creation screen offers [`HairStyle::A`] and [`HairStyle::B`], items give the others, and
/// which codes the client draws is the appearance systems' to settle. The named codes are those of the reference
/// server's hair style enum.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HairStyle(u8);

impl HairStyle {
    /// `0`, the first style of character creation.
    pub const A: Self = Self(0);
    /// `1`, the second style of character creation.
    pub const B: Self = Self(1);
    /// `2`.
    pub const GEL: Self = Self(2);
    /// `3`.
    pub const WAX: Self = Self(3);
    /// `4`.
    pub const NO_HAIR: Self = Self(4);
    /// `10` (female).
    pub const FRENCH_BRAID: Self = Self(10);
    /// `11` (female).
    pub const CHOPPY_BANGS: Self = Self(11);
    /// `12` (female).
    pub const FEMALE_SPECIAL: Self = Self(12);
    /// `13` (male).
    pub const FAUX_HAWK: Self = Self(13);
    /// `14` (male).
    pub const MALE_SPECIAL: Self = Self(14);
    /// `15` (male).
    pub const JELLY_ROLLS: Self = Self(15);

    /// The style of a game code.
    #[must_use]
    pub const fn new(code: u8) -> Self {
        Self(code)
    }

    /// The game's code.
    #[must_use]
    pub const fn code(self) -> u8 {
        self.0
    }
}

impl From<u8> for HairStyle {
    fn from(code: u8) -> Self {
        Self(code)
    }
}

impl From<HairStyle> for u8 {
    fn from(style: HairStyle) -> Self {
        style.0
    }
}

/// A character's hair colour: the client's palette number. The creation screen offers `0..=9`; dyes reach further,
/// so any code is kept.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct HairColor(u8);

impl HairColor {
    /// The colour of a palette number.
    #[must_use]
    pub const fn new(code: u8) -> Self {
        Self(code)
    }

    /// The palette number.
    #[must_use]
    pub const fn code(self) -> u8 {
        self.0
    }
}

impl From<u8> for HairColor {
    fn from(code: u8) -> Self {
        Self(code)
    }
}

impl From<HairColor> for u8 {
    fn from(color: HairColor) -> Self {
        color.0
    }
}
