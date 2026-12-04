//! The per-byte cipher of what the client sends on the channel.

use core::num::NonZeroU32;

use crate::error::{DecodeError, DecodeErrorKind};
use crate::field::Field;
use crate::reader::Reader;
use crate::writer::Writer;

/// The session key: the number the login server hands out in the server list, which the client sends back as its
/// first channel packet and which then keys the cipher of everything it sends.
///
/// Its low byte plus `0x40` is the cipher's offset, and bits 6 and 7 pick one of four rules. Always in
/// `1..=`[`SessionKey::MAX`]: the reference server uses zero for "no key yet", and both the client and the reference
/// server read the key (in `NsTeST` and in the session line) as a signed 32-bit number, so a larger one would not
/// survive the round trip.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct SessionKey(NonZeroU32);

impl SessionKey {
    /// The largest key: `i32::MAX`.
    pub const MAX: u32 = i32::MAX.unsigned_abs();

    /// The key of its number, or `None` for zero or a number above [`SessionKey::MAX`].
    #[must_use]
    pub const fn new(number: u32) -> Option<Self> {
        if number > Self::MAX {
            return None;
        }
        match NonZeroU32::new(number) {
            Some(n) => Some(Self(n)),
            None => None,
        }
    }

    /// The key's number.
    #[must_use]
    pub const fn get(self) -> u32 {
        self.0.get()
    }

    /// The value added or subtracted by the cipher.
    const fn offset(self) -> u8 {
        (self.0.get() as u8).wrapping_add(0x40)
    }

    /// Which of the four rules the cipher uses.
    const fn rule(self) -> u8 {
        ((self.0.get() >> 6) & 3) as u8
    }
}

/// Decimal, like every number on the wire; zero and numbers above [`SessionKey::MAX`] are refused.
impl Field<'_> for SessionKey {
    fn encode(&self, w: &mut Writer<'_>) {
        w.push_u64(u64::from(self.get()));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Self::new(u32::decode(r)?).ok_or(DecodeError::new(DecodeErrorKind::InvalidValue))
    }
}

/// The per-byte transformation applied to a channel stream after packing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Stage {
    /// None: what the server sends.
    Plain,
    /// The client's first packet, before it has a key: `b + 0x0F`.
    Handshake,
    /// Every later packet of the client.
    Keyed { offset: u8, rule: u8 },
}

impl Stage {
    pub(crate) const fn keyed(key: SessionKey) -> Self {
        Self::Keyed {
            offset: key.offset(),
            rule: key.rule(),
        }
    }

    /// Encrypts one byte (the client's side).
    pub(crate) const fn encrypt(self, byte: u8) -> u8 {
        match self {
            Self::Plain => byte,
            Self::Handshake => byte.wrapping_add(0x0F),
            Self::Keyed { offset, rule } => match rule {
                0 => byte.wrapping_add(offset),
                1 => byte.wrapping_sub(offset),
                2 => (byte ^ 0xC3).wrapping_add(offset),
                _ => (byte ^ 0xC3).wrapping_sub(offset),
            },
        }
    }

    /// Decrypts one byte (the server's side).
    pub(crate) const fn decrypt(self, byte: u8) -> u8 {
        match self {
            Self::Plain => byte,
            Self::Handshake => byte.wrapping_sub(0x0F),
            Self::Keyed { offset, rule } => match rule {
                0 => byte.wrapping_sub(offset),
                1 => byte.wrapping_add(offset),
                2 => byte.wrapping_sub(offset) ^ 0xC3,
                _ => byte.wrapping_add(offset) ^ 0xC3,
            },
        }
    }
}
