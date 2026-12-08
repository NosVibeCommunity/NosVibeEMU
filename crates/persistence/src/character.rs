//! Characters as stored (`docs/spec/characters/data.md`, "Character").

use crate::error::RepoError;
use crate::gold::NewGoldEvent;
use crate::item::{self, NewItem, NewItemEvent, StoredItem};
use crate::mate::{self, StoredMate};
use crate::starting::StartingValues;
use ids::{AccountId, CharacterId, CharacterSlot, Class, Gender, HairColor, HairStyle, MapId};
use serde::{Deserialize, Serialize};
use std::fmt;

/// How many character slots an account has: slots `0..CHARACTER_SLOTS`. The schema refuses any other slot, so a
/// character for a slot outside them is [`RepoError::Unstorable`].
///
/// Source: reference server, character creation (it refuses a slot above 3).
pub const CHARACTER_SLOTS: u8 = 4;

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

impl CharacterStats {
    /// Checks that every value fits its column: the unsigned 64-bit values are stored as `bigint`, so they must not
    /// exceed `i64::MAX` (no game value comes near), and the dignity is finite (JSON has no form for NaN or the
    /// infinities: it would be stored as `null`, and every later read would fail).
    ///
    /// # Errors
    /// [`RepoError::Unstorable`] naming the first column that does not fit.
    pub(crate) fn check_storable(&self) -> Result<(), RepoError> {
        if !self.extra.dignity.is_finite() {
            return Err(RepoError::Unstorable {
                column: "characters.extra.dignity",
            });
        }
        let wide = [
            (self.level_xp, "characters.level_xp"),
            (self.job_level_xp, "characters.job_level_xp"),
            (self.hero_xp, "characters.hero_xp"),
            (self.gold, "characters.gold"),
        ];
        match wide.into_iter().find(|(value, _)| i64::try_from(*value).is_err()) {
            Some((_, column)) => Err(RepoError::Unstorable { column }),
            None => Ok(()),
        }
    }
}

/// The part of a character that is never queried, stored as `jsonb` with a version (`extra_version`).
///
/// Version 5 (version 1 had no tattoos, version 2 no skills, quick bar or saved buffs, version 3 no quick bars per
/// specialist morph or refill day, version 4 five named options instead of every option's bit and no mute, bazaar
/// medal or family leave; each reads as version 5 without them: every quick bar slot of morph 0, never refilled, the
/// named options' bits, never muted, no medal, never left a family). Every change of the fields raises [`CharacterExtra::VERSION`]; the reader upgrades older versions (or a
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
    /// The day the daily specialist points were last refilled (the runtime's day number; version 4, 0: never).
    #[serde(default)]
    pub sp_refilled_day: u32,
    /// Miniland points.
    pub miniland_points: u32,
    /// Most pets the character may own at once.
    pub max_pets: u8,
    /// Most partners the character may own at once.
    pub max_partners: u8,
    /// Options of the game's option menu.
    pub options: CharacterOptions,
    /// The two tattoos (version 2).
    #[serde(default)]
    pub tattoos: [Option<StoredTattoo>; 2],
    /// The learned skills, by number (version 3; `ids::SkillVnum`).
    #[serde(default)]
    pub skills: Vec<u16>,
    /// The quick bar slots that hold something, by morph, bar then slot (version 3; the morph version 4).
    #[serde(default)]
    pub quick_bar: Vec<StoredQuickSlot>,
    /// The buffs that survive a logout, with the time each has left (version 3; filled from Phase 5's buffs).
    #[serde(default)]
    pub buffs: Vec<StoredBuff>,
    /// Until when the character may not chat, in microseconds since the Unix epoch (version 5; `$mute`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub muted_until: Option<i64>,
    /// The bazaar medal in force (version 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub bazaar_medal: Option<StoredMedal>,
    /// When the character last left a family, in microseconds since the Unix epoch (version 5; the rejoin cooldown).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub family_left_at: Option<i64>,
}

impl CharacterExtra {
    /// The version written with these fields.
    pub const VERSION: i16 = 5;

    /// Whether a row of `version` reads as these fields: this version, version 4 (named options), version 3 (no morph
    /// or refill day either), version 2 (no skills, quick bar or buffs either) and version 1 (no tattoos either).
    #[must_use]
    pub const fn reads(version: i16) -> bool {
        matches!(version, 1..=Self::VERSION)
    }
}

/// A tattoo as stored: a tattoo skill and its level.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredTattoo {
    /// The skill (`ids::SkillVnum`).
    pub skill: u16,
    /// Its level.
    pub level: u8,
}

/// A quick bar slot as stored: the bar and slot, and the client's three numbers of what it holds
/// (`docs/spec/combat/skills.md` §2).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredQuickSlot {
    /// The morph whose bars it is on: a specialist card's item morph, 0 untransformed (version 4).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub morph: u16,
    /// The bar (0 or 1).
    pub bar: u8,
    /// The slot (0 to 29).
    pub slot: u8,
    /// `0`: an item; `1`: a skill.
    pub kind: u8,
    /// An item's pocket, a skill's tab.
    pub group: i16,
    /// An item's slot, a skill's cast ID, an emote's number.
    pub value: i16,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `skip_serializing_if` passes a reference"
)]
const fn is_zero(value: &u16) -> bool {
    *value == 0
}

/// A buff that survives a logout, as stored: its card, the level it was applied at and the time it has left.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredBuff {
    /// The card (`ids::CardId`).
    pub card: u16,
    /// The level it was applied at.
    pub level: u8,
    /// Milliseconds left.
    pub remaining_ms: u64,
}

/// Options of the game's option menu that the server keeps per character (`gop 1..19`, D158): one bit per option,
/// bit `id - 1` set when the option is set **as stored**: the `…Blocked` options blocked, the auto-revives on, the hat
/// hidden. The client's check boxes send some of them inverted (`gop 1..5` as "allowed"); the world turns a box into
/// the stored value (`docs/spec/social/options.md`), this type only keeps it.
///
/// Stored as `{"bits": n}` from `characters.extra` version 5; version 4 and older stored five named flags, which read
/// into their bits ([`CharacterOptions::QUICK_GET_UP`], [`CharacterOptions::UI_BLOCKED`],
/// [`CharacterOptions::PET_AUTO_REVIVE`], [`CharacterOptions::PARTNER_AUTO_REVIVE`], [`CharacterOptions::HIDE_HAT`]).
///
/// Source: reference server, its character option handler and option enumeration (the numbers 1–19).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(from = "StoredOptions", into = "StoredOptions")]
pub struct CharacterOptions(u32);

impl CharacterOptions {
    /// 1: trade requests blocked.
    pub const EXCHANGE_BLOCKED: u8 = 1;
    /// 2: friend requests blocked.
    pub const FRIEND_REQUEST_BLOCKED: u8 = 2;
    /// 3: family invitations blocked.
    pub const FAMILY_REQUEST_BLOCKED: u8 = 3;
    /// 4: whispers blocked.
    pub const WHISPER_BLOCKED: u8 = 4;
    /// 5: group invitations blocked.
    pub const GROUP_REQUEST_BLOCKED: u8 = 5;
    /// 6: a fallen pet revives by itself.
    pub const PET_AUTO_REVIVE: u8 = 6;
    /// 7: a fallen partner revives by itself.
    pub const PARTNER_AUTO_REVIVE: u8 = 7;
    /// 9: the mouse aim lock.
    pub const MOUSE_AIM_LOCK: u8 = 9;
    /// 10: speakers and hero chat blocked.
    pub const HERO_CHAT_BLOCKED: u8 = 10;
    /// 11: get up quickly after a knock-down.
    pub const QUICK_GET_UP: u8 = 11;
    /// 12: others' emoticons hidden.
    pub const EMOTICONS_BLOCKED: u8 = 12;
    /// 13: others' HP bars hidden.
    pub const HP_BLOCKED: u8 = 13;
    /// 14: others' buffs hidden.
    pub const BUFF_BLOCKED: u8 = 14;
    /// 15: miniland invitations blocked.
    pub const MINILAND_INVITE_BLOCKED: u8 = 15;
    /// 16: the hat hidden (the character list then shows none).
    pub const HIDE_HAT: u8 = 16;
    /// 17: the reference server's "UI blocked" option, set on every new character; its effect in the client is an open
    /// question (`docs/spec/characters/data.md`).
    pub const UI_BLOCKED: u8 = 17;
    /// The highest option kept (18 and 19 are kept as sent: `docs/spec/social/options.md`).
    pub const LAST: u8 = 19;

    /// The options of these bits (bits above [`CharacterOptions::LAST`] are dropped).
    #[must_use]
    pub const fn from_bits(bits: u32) -> Self {
        Self(bits & ((1 << Self::LAST) - 1))
    }

    /// The bits.
    #[must_use]
    pub const fn bits(self) -> u32 {
        self.0
    }

    /// Whether option `id` (1 to [`CharacterOptions::LAST`]) is set; `false` for any other number.
    #[must_use]
    pub const fn get(self, id: u8) -> bool {
        id >= 1 && id <= Self::LAST && self.0 & (1 << (id - 1)) != 0
    }

    /// Sets or clears option `id`; a number outside 1 to [`CharacterOptions::LAST`] changes nothing.
    pub const fn set(&mut self, id: u8, on: bool) {
        if id >= 1 && id <= Self::LAST {
            if on {
                self.0 |= 1 << (id - 1);
            } else {
                self.0 &= !(1 << (id - 1));
            }
        }
    }

    /// The options with `id` set or cleared.
    #[must_use]
    pub const fn with(mut self, id: u8, on: bool) -> Self {
        self.set(id, on);
        self
    }

    /// Whether the hat is hidden ([`CharacterOptions::HIDE_HAT`]).
    #[must_use]
    pub const fn hide_hat(self) -> bool {
        self.get(Self::HIDE_HAT)
    }

    /// Whether a fallen pet revives by itself ([`CharacterOptions::PET_AUTO_REVIVE`]).
    #[must_use]
    pub const fn pet_auto_revive(self) -> bool {
        self.get(Self::PET_AUTO_REVIVE)
    }

    /// Whether a fallen partner revives by itself ([`CharacterOptions::PARTNER_AUTO_REVIVE`]).
    #[must_use]
    pub const fn partner_auto_revive(self) -> bool {
        self.get(Self::PARTNER_AUTO_REVIVE)
    }
}

/// [`CharacterOptions`] as `extra` holds it: the bits (version 5), or the five named flags of versions 1 to 4.
#[derive(Serialize, Deserialize)]
#[serde(untagged)]
enum StoredOptions {
    Bits {
        bits: u32,
    },
    #[serde(rename_all = "snake_case")]
    Flags {
        quick_get_up: bool,
        ui_blocked: bool,
        pet_auto_revive: bool,
        partner_auto_revive: bool,
        hide_hat: bool,
    },
}

impl From<StoredOptions> for CharacterOptions {
    fn from(stored: StoredOptions) -> Self {
        match stored {
            StoredOptions::Bits { bits } => Self::from_bits(bits),
            StoredOptions::Flags {
                quick_get_up,
                ui_blocked,
                pet_auto_revive,
                partner_auto_revive,
                hide_hat,
            } => Self::default()
                .with(Self::QUICK_GET_UP, quick_get_up)
                .with(Self::UI_BLOCKED, ui_blocked)
                .with(Self::PET_AUTO_REVIVE, pet_auto_revive)
                .with(Self::PARTNER_AUTO_REVIVE, partner_auto_revive)
                .with(Self::HIDE_HAT, hide_hat),
        }
    }
}

impl From<CharacterOptions> for StoredOptions {
    fn from(options: CharacterOptions) -> Self {
        Self::Bits { bits: options.0 }
    }
}

/// A bazaar medal in force (`extra.bazaar_medal`, version 5): its tier and its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredMedal {
    /// Its tier (the bazaar's numbers: 1 silver, 2 gold; `docs/plan/phase-8.md`, D167).
    pub tier: u8,
    /// When it ends, in microseconds since the Unix epoch.
    pub until: i64,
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
    /// Its items, in place order: every item when read alone
    /// ([`CharacterRepository::character_in_slot`](crate::CharacterRepository::character_in_slot)), the worn ones in
    /// a list ([`CharacterRepository::list_characters`](crate::CharacterRepository::list_characters)).
    pub items: Vec<StoredItem>,
    /// Its pets and partners (`mates`, migration 0005), by kind then slot: read with the character alone
    /// ([`CharacterRepository::character_in_slot`](crate::CharacterRepository::character_in_slot)), empty in a list.
    pub mates: Vec<StoredMate>,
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
    /// Its starting items: the database numbers them, and logs each as created (source `start`).
    pub items: Vec<NewItem>,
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
            items: start.items.clone(),
        }
    }

    /// Checks that every value fits its column: the slot is below [`CHARACTER_SLOTS`], and the stats fit
    /// ([`CharacterStats::check_storable`]).
    ///
    /// # Errors
    /// [`RepoError::Unstorable`] naming the first column that does not fit.
    pub(crate) fn check_storable(&self) -> Result<(), RepoError> {
        if self.slot.get() >= CHARACTER_SLOTS {
            return Err(RepoError::Unstorable {
                column: "characters.slot",
            });
        }
        self.stats.check_storable()?;
        item::check_items(self.items.iter().map(|item| (None, item.place, &item.values)))
    }

    /// The stored character this becomes under `id`, with its items numbered by `ids` (in the order given).
    pub(crate) fn into_character(self, id: CharacterId, ids: &[ids::ItemInstanceId]) -> Character {
        let mut items: Vec<StoredItem> = self
            .items
            .into_iter()
            .zip(ids)
            .map(|(item, &id)| StoredItem {
                id,
                place: item.place,
                values: item.values,
            })
            .collect();
        items.sort_by_key(|item| item.place);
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
            items,
            mates: Vec::new(),
            save_version: 0,
        }
    }
}

/// What a save writes: the state of a character that changes in play (plan §9: core columns and the versioned `extra`,
/// its item rows, its item events). The world builds one from its live player.
#[derive(Debug, Clone, PartialEq)]
pub struct CharacterSnapshot {
    /// The character.
    pub id: CharacterId,
    /// Its progress and state, position included.
    pub stats: CharacterStats,
    /// Every item it owns, when the save writes its items: its rows become these (the ones not here are deleted).
    /// `None` leaves its rows as they are.
    pub items: Option<Vec<StoredItem>>,
    /// Item events to log; one stored before under the same key is not stored again.
    pub events: Vec<NewItemEvent>,
    /// Gold events to log (`gold_events`, D140); one stored before under the same key is not stored again.
    pub gold_events: Vec<NewGoldEvent>,
    /// Every companion it owns, when the save writes them: its `mates` rows become these. `None` leaves them.
    pub mates: Option<Vec<StoredMate>>,
    /// Its class, gender and hair, when the save writes them (a game master's `player.class`, `player.gender`,
    /// `player.hair_style`, `player.hair_color`). `None` leaves them.
    pub looks: Option<SavedLooks>,
}

/// The looks a save may change: the class, the gender and the hair (a game master's commands; a change to adventurer
/// resets the hair style).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SavedLooks {
    /// Its class.
    pub class: Class,
    /// Its gender.
    pub gender: Gender,
    /// Its hair style.
    pub hair_style: HairStyle,
    /// Its hair colour.
    pub hair_color: HairColor,
}

impl CharacterSnapshot {
    /// A snapshot of `stats` alone: the items and the events are left as they are.
    #[must_use]
    pub const fn of_stats(id: CharacterId, stats: CharacterStats) -> Self {
        Self {
            id,
            stats,
            items: None,
            events: Vec::new(),
            gold_events: Vec::new(),
            mates: None,
            looks: None,
        }
    }

    /// Checks that every value fits its column.
    pub(crate) fn check_storable(&self) -> Result<(), RepoError> {
        self.stats.check_storable()?;
        if let Some(items) = &self.items {
            item::check_items(items.iter().map(|item| (Some(item.id), item.place, &item.values)))?;
        }
        if let Some(mates) = &self.mates {
            mate::check_mates(mates)?;
        }
        item::check_events(&self.events)?;
        crate::gold::check_gold_events(&self.gold_events)
    }
}
