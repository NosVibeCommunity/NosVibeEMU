//! Item definitions and item instances.

use core::fmt;

/// The number ("vnum") of an item definition, as the client and the content know it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemVnum(u32);

impl ItemVnum {
    /// The ID of its number.
    #[must_use]
    pub const fn new(number: u32) -> Self {
        Self(number)
    }

    /// The ID's number.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0
    }
}

impl From<u32> for ItemVnum {
    fn from(number: u32) -> Self {
        Self(number)
    }
}

impl From<ItemVnum> for u32 {
    fn from(id: ItemVnum) -> Self {
        id.0
    }
}

impl fmt::Display for ItemVnum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// An item instance: one item a character owns, as numbered by the database's sequence (`items.id`).
///
/// Unique for audits and never reused, even after the item is destroyed (plan §9). The database hands the numbers out
/// in blocks (`docs/plan/phase-4.md`, D66), so a shard creates an item with an ID at once; `0` never names an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ItemInstanceId(u64);

impl ItemInstanceId {
    /// The ID with this number.
    #[must_use]
    pub const fn new(number: u64) -> Self {
        Self(number)
    }

    /// Its number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl From<u64> for ItemInstanceId {
    fn from(number: u64) -> Self {
        Self(number)
    }
}

impl From<ItemInstanceId> for u64 {
    fn from(id: ItemInstanceId) -> Self {
        id.0
    }
}

impl fmt::Display for ItemInstanceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
