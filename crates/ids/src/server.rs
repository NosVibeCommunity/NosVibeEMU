//! Servers.

use core::fmt;

/// A server (a world) in the server list the login sends, counted from 1 in list order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ServerId(u8);

impl ServerId {
    /// The ID of its number.
    #[must_use]
    pub const fn new(number: u8) -> Self {
        Self(number)
    }

    /// The ID's number.
    #[must_use]
    pub const fn get(self) -> u8 {
        self.0
    }
}

impl From<u8> for ServerId {
    fn from(number: u8) -> Self {
        Self(number)
    }
}

impl From<ServerId> for u8 {
    fn from(id: ServerId) -> Self {
        id.0
    }
}

impl fmt::Display for ServerId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
