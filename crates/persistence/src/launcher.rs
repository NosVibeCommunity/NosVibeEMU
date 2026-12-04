//! Launcher tokens: the codes a launcher hands to the client for the launcher login (`NoS0577`,
//! `docs/spec/connection/login.md`).
//!
//! Whatever issues a code (a launcher backend, the server's dev command) stores a [`NewLauncherToken`]; the login
//! redeems the code the client sends. Only the SHA-256 of a code is stored ([`LauncherCodeDigest`]), so a copy of the
//! table signs nobody in.

use crate::time::Timestamp;
use ids::AccountId;
use sha2::{Digest, Sha256};
use std::fmt;

/// The SHA-256 of a launcher code: what is stored and looked up, never the code itself.
///
/// Its `Debug` output does not show the bytes.
#[derive(Clone, PartialEq, Eq, Hash)]
pub struct LauncherCodeDigest([u8; Self::LEN]);

impl LauncherCodeDigest {
    /// Length of a SHA-256 digest in bytes.
    pub const LEN: usize = 32;

    /// The digest of a code, as the bytes the client sends (the text the launcher handed it).
    #[must_use]
    pub fn of(code: &[u8]) -> Self {
        Self(Sha256::digest(code).into())
    }

    /// The digest bytes.
    #[must_use]
    pub fn as_bytes(&self) -> &[u8; Self::LEN] {
        &self.0
    }
}

impl fmt::Debug for LauncherCodeDigest {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("LauncherCodeDigest(..)")
    }
}

/// A launcher token to store.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewLauncherToken {
    /// The digest of its code.
    pub code: LauncherCodeDigest,
    /// The account it signs in.
    pub account: AccountId,
    /// When it was issued.
    pub issued_at: Timestamp,
    /// Until when (exclusive) it signs in the first time.
    pub expires_at: Timestamp,
}

/// A stored launcher token, as the in-memory backend keeps it (the columns of `launcher_tokens`).
#[derive(Debug, Clone)]
pub(crate) struct StoredLauncherToken {
    pub(crate) token: NewLauncherToken,
    pub(crate) accepted_until: Option<Timestamp>,
}

impl StoredLauncherToken {
    /// Whether the code signs in at `now`: never used and not expired, or accepted and still in its window.
    pub(crate) fn signs_in_at(&self, now: Timestamp) -> bool {
        match self.accepted_until {
            None => now < self.token.expires_at,
            Some(until) => now < until,
        }
    }
}
