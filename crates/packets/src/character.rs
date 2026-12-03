//! Character traits that many packets carry: gender, hair, class.
//!
//! Source: reference server, character enums (the numbers are the client's).

use proto_derive::Packet;

/// A character's gender.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Gender {
    /// `0`.
    Male = 0,
    /// `1`.
    Female = 1,
}

/// A character's hair style. A new character has [`HairStyle::A`] or [`HairStyle::B`]; the others come from items.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum HairStyle {
    /// `0`, the first style of character creation.
    A = 0,
    /// `1`, the second style of character creation.
    B = 1,
    /// `2`.
    Gel = 2,
    /// `3`.
    Wax = 3,
    /// `4`.
    NoHair = 4,
    /// `10` (female).
    FrenchBraid = 10,
    /// `11` (female).
    ChoppyBangs = 11,
    /// `12` (female).
    FemaleSpecial = 12,
    /// `13` (male).
    FauxHawk = 13,
    /// `14` (male).
    MaleSpecial = 14,
    /// `15` (male).
    JellyRolls = 15,
}

/// A character's hair colour: the client's palette number. Character creation offers `0..=9`; dyes reach further.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HairColor(pub u8);

impl From<u8> for HairColor {
    fn from(number: u8) -> Self {
        Self(number)
    }
}

impl From<HairColor> for u8 {
    fn from(color: HairColor) -> Self {
        color.0
    }
}

/// A character's class.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Class {
    /// `0`, every new character but a martial artist.
    Adventurer = 0,
    /// `1`.
    Swordsman = 1,
    /// `2`.
    Archer = 2,
    /// `3`.
    Mage = 3,
    /// `4`, created at level 81 with its own packet.
    MartialArtist = 4,
}
