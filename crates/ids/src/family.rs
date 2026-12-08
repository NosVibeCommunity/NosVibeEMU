//! [`FamilyId`]: the identity of a family (Phase 8).

use core::fmt;

/// A family, as numbered by the database that stores it (an identity column: positive, never reused; `0` never names
/// a stored family).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct FamilyId(u64);

impl FamilyId {
    /// The ID with this number.
    #[must_use]
    pub const fn new(raw: u64) -> Self {
        Self(raw)
    }

    /// Its number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl From<u64> for FamilyId {
    fn from(raw: u64) -> Self {
        Self(raw)
    }
}

impl From<FamilyId> for u64 {
    fn from(id: FamilyId) -> Self {
        id.0
    }
}

impl fmt::Display for FamilyId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        fmt::Display::fmt(&self.0, f)
    }
}
