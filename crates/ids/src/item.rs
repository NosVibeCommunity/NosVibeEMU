//! Item definitions.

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
