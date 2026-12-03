//! Characters as stored (`docs/spec/characters/data.md`, "Character").

use crate::error::RepoError;
use crate::starting::StartingValues;
use ids::{AccountId, CharacterId, MapId};
use serde::{Deserialize, Serialize};
use std::fmt;

/// One of an account's character slots, `0..=3` (reference server: character creation refuses a slot above 3).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CharacterSlot(u8);

impl CharacterSlot {
    /// Number of slots per account.
    pub const COUNT: u8 = 4;

    /// The slot with this index, if it is below [`Self::COUNT`].
    #[must_use]
    pub const fn new(index: u8) -> Option<Self> {
        if index < Self::COUNT { Some(Self(index)) } else { None }
    }

    /// Its index.
    #[must_use]
    pub const fn index(self) -> u8 {
        self.0
    }
}

/// A character name as stored: 1 to [`CharacterName::MAX_LEN`] characters from `A`-`Z`, `a`-`z`, `0`-`9`, `_`, `-`
/// and `*` (the reference server's name pattern).
///
/// This is the storage invariant, which keeps comparison without case the same in both backends (ASCII only). The
/// stricter rules of the creation flow (3 to 14 characters for players, forbidden words) are the flow's to check
/// (`docs/spec/characters/data.md`, "Name rules").
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CharacterName(Box<str>);

impl CharacterName {
    /// Longest name the database accepts, in characters (the reference server's column size).
    pub const MAX_LEN: usize = 30;

    /// Checks `name`.
    ///
    /// # Errors
    /// [`CharacterNameError`] when it is empty, too long, or has a character outside the allowed set.
    pub fn new(name: &str) -> Result<Self, CharacterNameError> {
        if name.is_empty() {
            return Err(CharacterNameError::Empty);
        }
        if name.len() > Self::MAX_LEN {
            return Err(CharacterNameError::TooLong);
        }
        if !name.bytes().all(Self::allowed) {
            return Err(CharacterNameError::InvalidCharacter);
        }
        Ok(Self(name.into()))
    }

    /// Whether a byte may appear in a name.
    #[must_use]
    pub const fn allowed(byte: u8) -> bool {
        byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'-' | b'*')
    }

    /// The name as created.
    #[must_use]
    pub fn as_str(&self) -> &str {
        &self.0
    }

    /// Whether two names are the same for uniqueness: equal without ASCII case.
    #[must_use]
    pub fn same_as(&self, other: &Self) -> bool {
        self.0.eq_ignore_ascii_case(&other.0)
    }
}

impl fmt::Display for CharacterName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Why a character name cannot be stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CharacterNameError {
    /// The name is empty.
    Empty,
    /// The name is longer than [`CharacterName::MAX_LEN`].
    TooLong,
    /// The name has a character outside `A`-`Z`, `a`-`z`, `0`-`9`, `_`, `-`, `*`.
    InvalidCharacter,
}

impl fmt::Display for CharacterNameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Empty => "the character name is empty",
            Self::TooLong => "the character name is too long",
            Self::InvalidCharacter => "the character name has a character outside A-Z, a-z, 0-9, _, - and *",
        })
    }
}

impl std::error::Error for CharacterNameError {}

/// A character's class; the code is the game's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Class {
    /// Every new character except a martial artist starts as one.
    Adventurer,
    /// Swordsman.
    Swordsman,
    /// Archer.
    Archer,
    /// Mage.
    Mage,
    /// Martial artist, created at a high level from its own creation packet.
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

/// A character's gender; the code is the game's.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Gender {
    /// Male.
    Male,
    /// Female.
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

/// A hair style code of the game. New characters choose 0 or 1; others come from items later, so any code is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HairStyle(pub u8);

/// A hair colour code of the game. New characters choose 0 to 9; others come from items later, so any code is stored.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct HairColor(pub u8);

/// Where a character is: a map and a cell on its grid.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Position {
    /// The map.
    pub map: MapId,
    /// Column.
    pub x: u16,
    /// Row.
    pub y: u16,
}

/// The progress and state of a character that changes in play: core columns, queried or shown on the character list.
#[derive(Debug, Clone, PartialEq)]
pub struct CharacterStats {
    /// Level.
    pub level: u8,
    /// Experience towards the next level.
    pub level_xp: u64,
    /// Job level.
    pub job_level: u8,
    /// Experience towards the next job level.
    pub job_level_xp: u64,
    /// Hero level (0 until the character becomes a hero).
    pub hero_level: u8,
    /// Experience towards the next hero level.
    pub hero_xp: u64,
    /// Current hit points.
    pub hp: u32,
    /// Current mana points.
    pub mp: u32,
    /// Gold carried.
    pub gold: u64,
    /// Reputation; may become negative in play.
    pub reputation: i64,
    /// Where the character is.
    pub position: Position,
    /// Everything not queried, stored as versioned `jsonb`.
    pub extra: CharacterExtra,
}

/// The part of a character that is never queried, stored as `jsonb` with a version (`extra_version`).
///
/// Version 1. Every change of the fields raises [`CharacterExtra::VERSION`]; the reader upgrades older versions (or a
/// migration rewrites the rows), and refuses a newer version as [`RepoError::Corrupt`](crate::RepoError::Corrupt), so
/// an older server never reads a row and silently drops the fields it does not know.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterExtra {
    /// Dignity (the game shows it as a whole number; the reference server stores a float).
    pub dignity: f32,
    /// Specialist points of the daily allowance.
    pub sp_points: u32,
    /// Specialist points bought or earned on top.
    pub sp_additional_points: u32,
    /// Miniland points.
    pub miniland_points: u32,
    /// Most pets the character may own at once.
    pub max_pets: u8,
    /// Most partners the character may own at once.
    pub max_partners: u8,
    /// Options of the game's option menu.
    pub options: CharacterOptions,
}

impl CharacterExtra {
    /// The version written with these fields.
    pub const VERSION: i16 = 1;
}

/// Options of the game's option menu that the server keeps per character.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CharacterOptions {
    /// Get up quickly after being knocked down.
    pub quick_get_up: bool,
    /// The reference server's "UI blocked" option, set on every new character; its effect in the client is an open
    /// question (`docs/spec/characters/data.md`).
    pub ui_blocked: bool,
    /// Revive a fallen pet automatically.
    pub pet_auto_revive: bool,
    /// Revive a fallen partner automatically.
    pub partner_auto_revive: bool,
    /// Hide the hat (the character list then shows no hat).
    pub hide_hat: bool,
}

/// A stored character.
#[derive(Debug, Clone, PartialEq)]
pub struct Character {
    /// Its ID.
    pub id: CharacterId,
    /// The account it belongs to.
    pub account: AccountId,
    /// Its slot on the account.
    pub slot: CharacterSlot,
    /// Its name.
    pub name: CharacterName,
    /// Its class.
    pub class: Class,
    /// Its gender.
    pub gender: Gender,
    /// Its hair style.
    pub hair_style: HairStyle,
    /// Its hair colour.
    pub hair_color: HairColor,
    /// Progress and state.
    pub stats: CharacterStats,
    /// Incremented by every save; a save carrying an older version than the stored one is refused, so a late
    /// periodic save cannot overwrite a newer transactional one (plan §9). A new character has version 0.
    pub save_version: u64,
}

/// A character to create.
#[derive(Debug, Clone, PartialEq)]
pub struct NewCharacter {
    /// The account it belongs to.
    pub account: AccountId,
    /// The slot; must be free.
    pub slot: CharacterSlot,
    /// The name; must be unique among live characters, without case.
    pub name: CharacterName,
    /// Its class.
    pub class: Class,
    /// Its gender.
    pub gender: Gender,
    /// Its hair style.
    pub hair_style: HairStyle,
    /// Its hair colour.
    pub hair_color: HairColor,
    /// Its starting progress and state.
    pub stats: CharacterStats,
}

impl NewCharacter {
    /// A character with the player's choices and the starting values of its kind.
    #[must_use]
    pub fn new(
        account: AccountId,
        slot: CharacterSlot,
        name: CharacterName,
        appearance: (Gender, HairStyle, HairColor),
        start: &StartingValues,
    ) -> Self {
        let (gender, hair_style, hair_color) = appearance;
        Self {
            account,
            slot,
            name,
            class: start.class,
            gender,
            hair_style,
            hair_color,
            stats: start.stats.clone(),
        }
    }

    /// Checks that every value fits its column: the unsigned 64-bit values are stored as `bigint`, so they must not
    /// exceed `i64::MAX` (no game value comes near).
    ///
    /// # Errors
    /// [`RepoError::Unstorable`] naming the first column that does not fit.
    pub(crate) fn check_storable(&self) -> Result<(), RepoError> {
        let s = &self.stats;
        let wide = [
            (s.level_xp, "characters.level_xp"),
            (s.job_level_xp, "characters.job_level_xp"),
            (s.hero_xp, "characters.hero_xp"),
            (s.gold, "characters.gold"),
        ];
        match wide.into_iter().find(|(value, _)| i64::try_from(*value).is_err()) {
            Some((_, column)) => Err(RepoError::Unstorable { column }),
            None => Ok(()),
        }
    }

    /// The stored character this becomes under `id`.
    pub(crate) fn into_character(self, id: CharacterId) -> Character {
        Character {
            id,
            account: self.account,
            slot: self.slot,
            name: self.name,
            class: self.class,
            gender: self.gender,
            hair_style: self.hair_style,
            hair_color: self.hair_color,
            stats: self.stats,
            save_version: 0,
        }
    }
}
