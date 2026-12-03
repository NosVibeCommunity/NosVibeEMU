//! Monster definitions.

use core::fmt;

/// The number ("vnum") of a monster or NPC definition, as the client and the content know it. Mates (pets and
/// partners) are monsters too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MonsterVnum(u32);

impl MonsterVnum {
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

impl From<u32> for MonsterVnum {
    fn from(number: u32) -> Self {
        Self(number)
    }
}

impl From<MonsterVnum> for u32 {
    fn from(id: MonsterVnum) -> Self {
        id.0
    }
}

impl fmt::Display for MonsterVnum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
