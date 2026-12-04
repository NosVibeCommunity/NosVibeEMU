//! Portals: [`PortalId`] names a portal definition, [`PortalType`] is the client's code for how it looks and acts.

use core::fmt;

/// A portal definition of the content.
///
/// The client has no portal data (portals are server-only, `docs/spec/world/maps.md`); the number is the content's
/// own, chosen by whoever writes the portal documents (the importer numbers what it converts from 1). Like every
/// definition ID it names the definition, not one copy of it on a running map.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PortalId(u32);

impl PortalId {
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

impl From<u32> for PortalId {
    fn from(number: u32) -> Self {
        Self(number)
    }
}

impl From<PortalId> for u32 {
    fn from(id: PortalId) -> Self {
        id.0
    }
}

impl fmt::Display for PortalId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// A portal's type: the signed code the client receives in `gp` and draws the portal by.
///
/// Any code is kept: the named ones are those of the reference server's portal type enum, which notes that the client
/// treats several other ranges like [`PortalType::EFFECT`]. Which types a player may take is the portal system's rule,
/// not this type's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PortalType(i8);

impl PortalType {
    /// `-1`: an ordinary portal between two maps.
    pub const MAP: Self = Self(-1);
    /// `0`: a time-space portal.
    pub const TIME_SPACE_NORMAL: Self = Self(0);
    /// `1`: closed.
    pub const CLOSED: Self = Self(1);
    /// `2`: open.
    pub const OPEN: Self = Self(2);
    /// `3`: to a miniland.
    pub const MINILAND: Self = Self(3);
    /// `4`: the end of a time-space.
    pub const TIME_SPACE_END: Self = Self(4);
    /// `5`: the end of a time-space, closed.
    pub const TIME_SPACE_END_CLOSED: Self = Self(5);
    /// `6`: an exit.
    pub const EXIT: Self = Self(6);
    /// `7`: an exit, closed.
    pub const EXIT_CLOSED: Self = Self(7);
    /// `8`: a raid.
    pub const RAID: Self = Self(8);
    /// `9`: drawn as an effect (the reference server notes the same for `13..=19` and `20..=126`).
    pub const EFFECT: Self = Self(9);
    /// `10`: an angel raid.
    pub const ANGEL_RAID: Self = Self(10);
    /// `11`: a demon raid.
    pub const DEMON_RAID: Self = Self(11);
    /// `12`: a time-space.
    pub const TIME_SPACE: Self = Self(12);
    /// `20`: a shop teleport.
    pub const SHOP_TELEPORT: Self = Self(20);

    /// The type of a client code.
    #[must_use]
    pub const fn new(code: i8) -> Self {
        Self(code)
    }

    /// The client's code.
    #[must_use]
    pub const fn code(self) -> i8 {
        self.0
    }
}

impl From<i8> for PortalType {
    fn from(code: i8) -> Self {
        Self(code)
    }
}

impl From<PortalType> for i8 {
    fn from(kind: PortalType) -> Self {
        kind.0
    }
}
