//! Items as stored (`docs/spec/items/instances.md` §4): one row per item instance a character owns, and the
//! append-only log of item events.

use crate::error::RepoError;
use crate::time::Timestamp;
use ids::{CharacterId, EquipSlot, ItemInstanceId, ItemVnum, Pocket, Rarity};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// How many slots a pocket has in the schema (0 to 47).
pub const POCKET_SLOTS: u8 = 48;

/// Where an item is: a slot of a pocket, or worn in an equipment slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemPlace {
    /// A slot of a pocket, below [`POCKET_SLOTS`].
    Pocket(Pocket, u8),
    /// Worn.
    Worn(EquipSlot),
}

/// The `place` code of a worn slot: 100 + the slot's code.
const WORN: i16 = 100;

impl ItemPlace {
    /// The `place` and `slot` columns.
    #[must_use]
    pub fn columns(self) -> (i16, i16) {
        match self {
            Self::Pocket(pocket, slot) => (i16::from(pocket.code()), i16::from(slot)),
            Self::Worn(slot) => (WORN + i16::from(slot.code()), 0),
        }
    }

    /// The place of the `place` and `slot` columns, if they name one.
    #[must_use]
    pub fn from_columns(place: i16, slot: i16) -> Option<Self> {
        if place >= WORN {
            let code = u8::try_from(place - WORN).ok()?;
            return (slot == 0).then_some(Self::Worn(EquipSlot::from_code(code)?));
        }
        let pocket = Pocket::from_code(u8::try_from(place).ok()?)?;
        let slot = u8::try_from(slot).ok().filter(|slot| *slot < POCKET_SLOTS)?;
        Some(Self::Pocket(pocket, slot))
    }

    /// Whether it is worn.
    #[must_use]
    pub const fn is_worn(self) -> bool {
        matches!(self, Self::Worn(_))
    }

    /// Whether the schema has it: a pocket slot below [`POCKET_SLOTS`], or any worn slot.
    #[must_use]
    pub const fn exists(self) -> bool {
        match self {
            Self::Pocket(_, slot) => slot < POCKET_SLOTS,
            Self::Worn(_) => true,
        }
    }
}

/// An item's values: everything but its number and place.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemValues {
    /// Its definition.
    pub vnum: ItemVnum,
    /// How many, at least 1.
    pub amount: u16,
    /// Its rarity.
    pub rarity: Rarity,
    /// Its upgrade.
    pub upgrade: u8,
    /// The character it is bound to.
    pub bound_to: Option<CharacterId>,
    /// When it expires.
    pub expires_at: Option<Timestamp>,
    /// What is never queried: the rarity's bonus and the lines.
    pub lines: ItemLines,
}

impl ItemValues {
    /// An ordinary item: rarity 0, no upgrade, binding, expiry, bonus or lines.
    #[must_use]
    pub fn new(vnum: ItemVnum, amount: u16) -> Self {
        Self {
            vnum,
            amount,
            rarity: Rarity::NORMAL,
            upgrade: 0,
            bound_to: None,
            expires_at: None,
            lines: ItemLines::default(),
        }
    }
}

/// A stored item.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredItem {
    /// Its number.
    pub id: ItemInstanceId,
    /// Where it is.
    pub place: ItemPlace,
    /// Its values.
    pub values: ItemValues,
}

/// An item of a new character: the database numbers it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewItem {
    /// Where it is.
    pub place: ItemPlace,
    /// Its values.
    pub values: ItemValues,
}

/// The `lines` column: an item's values that are never queried, versioned (`lines_version`). Empty for most items,
/// then stored as `NULL`.
///
/// Version 1. As for `characters.extra`, every change of the fields raises [`ItemLines::VERSION`], and a row with a
/// newer version is refused as [`RepoError::Corrupt`], never read without what it does not know.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ItemLines {
    /// What the rarity added when the item was made.
    #[serde(default, skip_serializing_if = "StoredBonus::is_none")]
    pub bonus: StoredBonus,
    /// The shell of a weapon or armour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub shell: Option<StoredShell>,
    /// The carved runes of a weapon or armour.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runes: Option<StoredRunes>,
    /// A jewel's cellon lines.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub cellons: Vec<StoredOptionLine>,
    /// A fairy's element rate beyond its definition's.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fairy_rate: Option<u16>,
}

impl ItemLines {
    /// The version written with these fields.
    pub const VERSION: i16 = 1;

    /// Whether it holds nothing (stored as `NULL`).
    #[must_use]
    pub fn is_empty(&self) -> bool {
        *self == Self::default()
    }
}

/// What an item's rarity added (`ItemLines::bonus`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredBonus {
    /// Least damage.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub min_damage: i32,
    /// Most damage.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub max_damage: i32,
    /// Hit rate.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub hit_rate: i32,
    /// Melee defence.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub melee_defence: i32,
    /// Ranged defence.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub ranged_defence: i32,
    /// Magic defence.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub magic_defence: i32,
    /// Dodge.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dodge: i32,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's `skip_serializing_if` passes a reference"
)]
const fn is_zero(value: &i32) -> bool {
    *value == 0
}

impl StoredBonus {
    /// Whether it adds nothing.
    #[must_use]
    pub fn is_none(&self) -> bool {
        *self == Self::default()
    }
}

/// The grade a shell line was drawn at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StoredShellGrade {
    /// C.
    C,
    /// B.
    B,
    /// A.
    A,
    /// S.
    S,
    /// PvP.
    Pvp,
}

/// A shell's lines.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredShell {
    /// The shell's level.
    pub level: u16,
    /// Its lines, in order.
    pub lines: Vec<StoredShellLine>,
}

/// A shell line: its grade, the option's code and its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredShellLine {
    /// The grade it was drawn at.
    pub grade: StoredShellGrade,
    /// The option's code.
    pub option: u8,
    /// Its value.
    pub value: i32,
}

/// A cellon line: the option's code and its value.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredOptionLine {
    /// The option's code.
    pub option: u8,
    /// Its value.
    pub value: i32,
}

/// Carved runes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredRunes {
    /// The carving level.
    pub level: u8,
    /// Its lines, in order.
    pub lines: Vec<StoredRuneLine>,
}

/// A carved rune line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StoredRuneLine {
    /// The rune's number.
    pub rune: u16,
    /// The tier of its values.
    pub tier: u8,
}

/// What happened to an item (`item_events.kind`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ItemEventKind {
    /// It was made.
    Created,
    /// It no longer exists.
    Destroyed,
    /// Its values changed.
    Changed,
    /// A tattoo slot changed (set, replaced or cleared): an event of no item.
    Tattoo,
}

impl ItemEventKind {
    /// Its name as stored.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Destroyed => "destroyed",
            Self::Changed => "changed",
            Self::Tattoo => "tattoo",
        }
    }

    /// The kind of a stored name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "created" => Self::Created,
            "destroyed" => Self::Destroyed,
            "changed" => Self::Changed,
            "tattoo" => Self::Tattoo,
            _ => return None,
        })
    }
}

/// An item event to store with a save. Its key (the version of the first snapshot that carried it, and its order
/// there) makes a second store of it a no-op: a snapshot may carry an event an earlier stored one carried already.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewItemEvent {
    /// Its key: (save version, order).
    pub key: (u64, u32),
    /// When it happened.
    pub at: Timestamp,
    /// What happened.
    pub kind: ItemEventKind,
    /// The item; `None` exactly for a tattoo change ([`ItemEventKind::Tattoo`]).
    pub item: Option<ItemInstanceId>,
    /// Its definition; for a tattoo change, the design's item (after the change, else before; 0 when the content no
    /// longer has the design).
    pub vnum: ItemVnum,
    /// Its amount after the event (what was destroyed, for a destruction); for a tattoo change, 1 when a tattoo is
    /// held after it, 0 when it was cleared.
    pub amount: u16,
    /// What did it.
    pub source: String,
    /// More, as a JSON object's text.
    pub detail: Option<String>,
}

/// A stored item event, of a character.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredItemEvent {
    /// The character whose save stored it.
    pub character: CharacterId,
    /// The event.
    pub event: NewItemEvent,
}

/// A run of consecutive item numbers [`crate::ItemRepository::reserve_item_ids`] handed out.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IdRun {
    /// The first.
    pub first: ItemInstanceId,
    /// How many.
    pub count: u32,
}

/// Checks that an item fits its columns.
pub(crate) fn check_values(values: &ItemValues) -> Result<(), RepoError> {
    if values.amount == 0 {
        return Err(RepoError::Unstorable { column: "items.amount" });
    }
    if values.bound_to.is_some_and(|c| i64::try_from(c.get()).is_err()) {
        return Err(RepoError::Unstorable {
            column: "items.bound_to",
        });
    }
    Ok(())
}

/// Checks that items fit their columns and that no number or place is given twice.
pub(crate) fn check_items<'a>(
    items: impl Iterator<Item = (Option<ItemInstanceId>, ItemPlace, &'a ItemValues)>,
) -> Result<(), RepoError> {
    let mut places = BTreeSet::new();
    let mut ids = BTreeSet::new();
    for (id, place, values) in items {
        if !place.exists() {
            return Err(RepoError::Unstorable { column: "items.slot" });
        }
        if !places.insert(place) {
            return Err(RepoError::Unstorable { column: "items.place" });
        }
        if let Some(id) = id
            && (id.get() == 0 || i64::try_from(id.get()).is_err() || !ids.insert(id))
        {
            return Err(RepoError::Unstorable { column: "items.id" });
        }
        check_values(values)?;
    }
    Ok(())
}

/// Checks that events fit their columns: the key fits, an item's event names a storable item and a tattoo change none,
/// the detail is a JSON object.
pub(crate) fn check_events(events: &[NewItemEvent]) -> Result<(), RepoError> {
    for event in events {
        if i64::try_from(event.key.0).is_err() {
            return Err(RepoError::Unstorable {
                column: "item_events.save_version",
            });
        }
        let item = match (event.kind, event.item) {
            (ItemEventKind::Tattoo, None) => true,
            (ItemEventKind::Tattoo, Some(_)) | (_, None) => false,
            (_, Some(item)) => i64::try_from(item.get()).is_ok() && item.get() != 0,
        };
        if !item {
            return Err(RepoError::Unstorable {
                column: "item_events.item_id",
            });
        }
        if let Some(detail) = &event.detail {
            let object = serde_json::from_str::<serde_json::Value>(detail).is_ok_and(|value| value.is_object());
            if !object {
                return Err(RepoError::Unstorable {
                    column: "item_events.detail",
                });
            }
        }
    }
    Ok(())
}

/// The `lines` column's text and version, or `None` for an item with none.
pub(crate) fn lines_column(lines: &ItemLines) -> Result<Option<String>, RepoError> {
    if lines.is_empty() {
        return Ok(None);
    }
    serde_json::to_string(lines)
        .map(Some)
        .map_err(|_| RepoError::Unstorable { column: "items.lines" })
}

/// The lines of a stored `lines` column and its version.
pub(crate) fn lines_of(text: Option<&str>, version: Option<i16>) -> Result<ItemLines, RepoError> {
    match (text, version) {
        (None, None) => Ok(ItemLines::default()),
        (Some(text), Some(ItemLines::VERSION)) => {
            serde_json::from_str(text).map_err(|_| RepoError::Corrupt { column: "items.lines" })
        }
        _ => Err(RepoError::Corrupt { column: "items.lines" }),
    }
}
