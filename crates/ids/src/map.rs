//! [`MapId`]: a map of the game world.

use core::fmt;

/// A map definition: the number the game data and the client use for a map (its "vnum").
///
/// It names the map's definition, not one running copy of it: every channel and every instance of a map shares this
/// ID. Map numbers of the game fit in 16 bits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MapId(u16);

impl MapId {
    /// The ID with this number.
    #[must_use]
    pub const fn new(raw: u16) -> Self {
        Self(raw)
    }

    /// Its number.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl From<u16> for MapId {
    fn from(raw: u16) -> Self {
        Self(raw)
    }
}

impl From<MapId> for u16 {
    fn from(id: MapId) -> Self {
        id.0
    }
}

impl fmt::Display for MapId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}
