//! The 64-bit FNV-1a hash the content digest is built from (`docs/spec/content/reload.md` §1, decision D50).

use core::fmt;

/// The FNV-1a hash of some bytes: what a grid's digest is, and what the change log names a file's bytes by.
#[must_use]
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = Fnv1a::new();
    hash.bytes(bytes);
    hash.finish()
}

/// The 64-bit FNV-1a hash, fed bytes or formatted text (no allocation).
pub struct Fnv1a(u64);

impl Fnv1a {
    #[expect(clippy::new_without_default, reason = "public only for the crate `content`")]
    pub const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    pub const fn finish(&self) -> u64 {
        self.0
    }
}

impl fmt::Write for Fnv1a {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.bytes(text.as_bytes());
        Ok(())
    }
}
