//! Fixtures (`scenarios/fixtures/<name>.toml`): an account and its characters in a known state, in the form the
//! server's `fixture.apply` takes (`docs/spec/toolkit/commands.md` §10), written in TOML (plan D20).
//!
//! Live mode sends a fixture to `fixture.apply` as JSON, unchanged but for the place `quick_login` gives; the
//! simulator applies it itself with the same rules ([`Fixture::record`]), so a fixture that one mode refuses the
//! other refuses too.

use content::{CellPos, Content};
use core::fmt;
use ids::{CharacterId, Gender, HairColor, HairStyle, MapId};
use persistence::{CHARACTER_SLOTS, CharacterName, LoginName, StartingValues};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use testkit::sim::{CharacterRecord, Role};

/// A fixture: what `fixture.apply` takes.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Fixture {
    /// The account's login name.
    pub account: String,
    /// The password of an account the fixture creates; live mode signs in with it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub password: Option<String>,
    /// The account's role (`player` when absent): `player`, `moderator`, `trial-gm`, `gm`, `admin`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub role: Option<String>,
    /// The characters, each put in its slot.
    #[serde(default)]
    pub characters: Vec<FixtureCharacter>,
}

/// One character of a fixture.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureCharacter {
    /// Its slot, below 4.
    pub slot: u8,
    /// Its name.
    pub name: String,
    /// `adventurer` (the default) or `martial_artist`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub class: Option<String>,
    /// `0` (the default) or `1`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gender: Option<u8>,
    /// Its level, at least 1 (the class's starting level when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub level: Option<u8>,
    /// Its job level, at least 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub job_level: Option<u8>,
    /// Its map; with `x` and `y`, a walkable cell. All three absent: the content's start.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub map: Option<u16>,
    /// The cell's column.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<u16>,
    /// The cell's row.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<u16>,
    /// Its items: exactly these (none when absent).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub items: Vec<FixtureItem>,
    /// Its tattoos, at most two.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tattoos: Vec<FixtureTattoo>,
}

/// An item of a fixture's character, as `fixture.apply` takes it (`runtime::fixture::ItemSpec`).
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureItem {
    /// The definition.
    pub vnum: u32,
    /// How many (1 when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub amount: Option<u16>,
    /// Its rarity (0 when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub rarity: Option<i8>,
    /// Its upgrade (0 when absent).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub upgrade: Option<u8>,
    /// The worn slot's name (`main_weapon`, `armor`, ...).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub worn: Option<String>,
    /// The pocket slot (the first free one when absent and not worn).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub slot: Option<u8>,
    /// A shell.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<FixtureShell>,
    /// Carved runes.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runes: Option<FixtureRunes>,
    /// Cellon lines, `[option, value]` each.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cellons: Vec<(u8, i32)>,
    /// A fairy's element rate beyond its definition's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fairy: Option<u16>,
}

/// A shell: its grade (`c`, `b`, `a`, `s`, `pvp`), its level and its lines, `[option, value]` each.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureShell {
    /// The grade.
    pub grade: String,
    /// The level.
    pub level: u16,
    /// The lines.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<(u8, i32)>,
}

/// Carved runes: the level and the lines, `[rune, tier]` each.
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureRunes {
    /// The carving level.
    pub level: u8,
    /// The lines.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub lines: Vec<(u16, u8)>,
}

/// A tattoo: a tattoo skill and its level (0 to 9).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct FixtureTattoo {
    /// The skill.
    pub skill: u16,
    /// Its level.
    pub level: u8,
}

impl FixtureItem {
    fn spec(&self) -> runtime::fixture::ItemSpec {
        runtime::fixture::ItemSpec {
            vnum: self.vnum,
            amount: self.amount,
            rarity: self.rarity,
            upgrade: self.upgrade,
            worn: self.worn.clone(),
            slot: self.slot,
            shell: self.shell.as_ref().map(|s| (s.grade.clone(), s.level, s.lines.clone())),
            runes: self.runes.as_ref().map(|r| (r.level, r.lines.clone())),
            cellons: self.cellons.clone(),
            fairy: self.fairy,
        }
    }
}

/// Where `quick_login` puts the character it plays, instead of the fixture's place.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Place {
    /// The map.
    pub map: Option<u16>,
    /// The cell's column.
    pub x: Option<u16>,
    /// The cell's row.
    pub y: Option<u16>,
}

/// Why a fixture cannot be used. The texts of [`FixtureError::Invalid`] are those of the server's `fixture.apply`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum FixtureError {
    /// A fixture's name is a plain word: lowercase letters, digits and `_`.
    BadName(String),
    /// The file cannot be read.
    Unreadable(PathBuf, std::io::ErrorKind),
    /// The file is not a fixture: the TOML reader's message.
    Malformed(PathBuf, String),
    /// The fixture has no character in this slot.
    NoCharacter(u8),
    /// The fixture breaks a rule of `fixture.apply`.
    Invalid(&'static str),
}

impl fmt::Display for FixtureError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadName(name) => write!(f, "`{name}` is not a fixture name (lowercase letters, digits and `_`)"),
            Self::Unreadable(path, kind) => write!(f, "{}: {kind}", path.display()),
            Self::Malformed(path, message) => write!(f, "{}: {message}", path.display()),
            Self::NoCharacter(slot) => write!(f, "the fixture has no character in slot {slot}"),
            Self::Invalid(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for FixtureError {}

/// Reads the fixture `name` of `dir` (`<dir>/<name>.toml`).
///
/// # Errors
/// [`FixtureError`] when the name, the file or its form is wrong.
pub fn load(dir: &Path, name: &str) -> Result<Fixture, FixtureError> {
    let plain = !name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_');
    if !plain {
        return Err(FixtureError::BadName(name.to_owned()));
    }
    let path = dir.join(format!("{name}.toml"));
    let text = std::fs::read_to_string(&path).map_err(|e| FixtureError::Unreadable(path.clone(), e.kind()))?;
    toml::from_str(&text).map_err(|e| FixtureError::Malformed(path, e.message().to_owned()))
}

/// A role by the name fixtures and commands give it.
#[must_use]
pub fn role(name: &str) -> Option<Role> {
    Some(match name {
        "player" => Role::Player,
        "moderator" => Role::Moderator,
        "trial-gm" => Role::TrialGameMaster,
        "gm" => Role::GameMaster,
        "admin" => Role::Administrator,
        _ => return None,
    })
}

fn invalid(why: &'static str) -> FixtureError {
    FixtureError::Invalid(why)
}

impl Fixture {
    /// The slot a login plays: `slot` when given, else the fixture's first character's.
    ///
    /// # Errors
    /// [`FixtureError::NoCharacter`] when the fixture has no such character.
    pub fn slot(&self, slot: Option<u8>) -> Result<u8, FixtureError> {
        match slot {
            Some(slot) if self.characters.iter().any(|c| c.slot == slot) => Ok(slot),
            Some(slot) => Err(FixtureError::NoCharacter(slot)),
            None => self
                .characters
                .first()
                .map(|c| c.slot)
                .ok_or(FixtureError::NoCharacter(0)),
        }
    }

    /// The character in `slot`.
    ///
    /// # Errors
    /// [`FixtureError::NoCharacter`].
    pub fn character(&self, slot: u8) -> Result<&FixtureCharacter, FixtureError> {
        self.characters
            .iter()
            .find(|c| c.slot == slot)
            .ok_or(FixtureError::NoCharacter(slot))
    }

    /// This fixture with the character of `slot` put on `place` (when it names one).
    #[must_use]
    pub fn placed(&self, slot: u8, place: Place) -> Self {
        let mut fixture = self.clone();
        if place != Place::default() {
            for character in fixture.characters.iter_mut().filter(|c| c.slot == slot) {
                (character.map, character.x, character.y) = (place.map, place.x, place.y);
            }
        }
        fixture
    }

    /// The fixture as `fixture.apply`'s JSON argument.
    ///
    /// # Panics
    /// Never: the fixture's fields are strings, numbers and lists.
    #[must_use]
    pub fn to_json(&self) -> serde_json::Value {
        serde_json::to_value(self).unwrap_or_else(|e| unreachable!("a fixture is plain data: {e}"))
    }

    /// The account's checks of `fixture.apply` that need no database: its name, its role, the slots, and the
    /// password a new account needs.
    ///
    /// # Errors
    /// [`FixtureError::Invalid`].
    pub fn check_account(&self, creates: bool) -> Result<Role, FixtureError> {
        LoginName::new(&self.account).map_err(|_| invalid("the account name is not valid"))?;
        let role = match self.role.as_deref() {
            None => Role::Player,
            Some(text) => role(text).ok_or(invalid("the role must be player, moderator, trial-gm, gm or admin"))?,
        };
        let mut slots = std::collections::BTreeSet::new();
        if !self.characters.iter().all(|c| slots.insert(c.slot)) {
            return Err(invalid("two characters of the fixture take one slot"));
        }
        if creates {
            let password = self
                .password
                .as_deref()
                .ok_or(invalid("a new account needs a password"))?;
            if !lobby::rules::password_allowed(password) {
                return Err(invalid("the password is not one a client can send"));
            }
        }
        Ok(role)
    }
}

impl FixtureCharacter {
    /// The character as the simulator stores it: what `fixture.apply` creates and saves once (version 1), so the
    /// world puts it on the fixture's place rather than where a new character starts; its items numbered from
    /// `first_item` in the order listed (as many as [`FixtureCharacter::items`]).
    ///
    /// # Errors
    /// [`FixtureError::Invalid`] with `fixture.apply`'s reason.
    pub fn record(&self, id: CharacterId, first_item: u64, content: &Content) -> Result<CharacterRecord, FixtureError> {
        if self.slot >= CHARACTER_SLOTS {
            return Err(invalid("a character's slot is out of range"));
        }
        let name = CharacterName::new(&self.name).map_err(|_| invalid("a character's name is not valid"))?;
        let mut start = match self.class.as_deref() {
            None | Some("adventurer") => StartingValues::adventurer(),
            Some("martial_artist") => StartingValues::martial_artist(),
            // The classes a character changes to: the adventurer's starting values with the class (task 4.7).
            Some(class @ ("swordsman" | "archer" | "mage")) => StartingValues {
                class: match class {
                    "swordsman" => ids::Class::Swordsman,
                    "archer" => ids::Class::Archer,
                    _ => ids::Class::Mage,
                },
                ..StartingValues::adventurer()
            },
            Some(_) => return Err(invalid("a character's class is not one of the game's five")),
        };
        let gender =
            Gender::from_code(self.gender.unwrap_or(0)).ok_or(invalid("a character's gender must be 0 or 1"))?;
        if let Some(level) = self.level {
            if level == 0 {
                return Err(invalid("a character's level must be at least 1"));
            }
            start.stats.level = level;
        }
        if let Some(job_level) = self.job_level {
            if job_level == 0 {
                return Err(invalid("a character's job level must be at least 1"));
            }
            start.stats.job_level = job_level;
        }
        let (map, cell) = match (self.map, self.x, self.y) {
            (None, None, None) => {
                let start = content.view::<runtime::HostReads>().world().start();
                (start.map, start.cell)
            }
            (Some(map), Some(x), Some(y)) => {
                let grid = content
                    .view::<runtime::HostReads>()
                    .grid(MapId::new(map))
                    .ok_or(invalid("a character's map does not exist"))?;
                let cell = CellPos::new(x, y);
                if !grid.is_walkable(cell) {
                    return Err(invalid("a character's cell is not walkable"));
                }
                (MapId::new(map), cell)
            }
            _ => return Err(invalid("a character's place needs map, x and y together")),
        };
        let specs: Vec<runtime::fixture::ItemSpec> = self.items.iter().map(FixtureItem::spec).collect();
        let items = runtime::fixture::fixture_items(content, &specs).map_err(invalid)?;
        let tattoos: Vec<(u16, u8)> = self.tattoos.iter().map(|t| (t.skill, t.level)).collect();
        start.stats.extra.tattoos = runtime::fixture::fixture_tattoos(content, &tattoos).map_err(invalid)?;
        let rows: Vec<persistence::StoredItem> = (first_item..)
            .zip(items)
            .map(|(number, item)| persistence::StoredItem {
                id: ids::ItemInstanceId::new(number),
                place: item.place,
                values: item.values,
            })
            .collect();
        let stored = runtime::fixture::stored_items(&rows, &start.stats.extra.tattoos);
        let stats = &start.stats;
        Ok(CharacterRecord {
            id,
            name: name.as_str().into(),
            class: start.class,
            gender,
            // `fixture.apply` gives every character the first hair style and colour.
            hair_style: HairStyle::A,
            hair_color: HairColor::new(0),
            level: stats.level,
            job_level: stats.job_level,
            hero_level: stats.hero_level,
            hp: stats.hp,
            mp: stats.mp,
            map,
            cell,
            items: Box::new(stored),
            progress: Default::default(),
            save_version: 1,
        })
    }
}
