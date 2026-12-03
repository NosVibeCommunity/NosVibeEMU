//! Field codecs: how one value is written and read.

use crate::error::{DecodeError, DecodeErrorKind};
use crate::reader::Reader;
use crate::writer::Writer;

/// A value that is one field of a packet (or a fixed group of fields, for a sub-packet).
///
/// `encode` writes the value only; the container writes the separators between fields. `decode` reads exactly the
/// fields the value is made of. `#[derive(Packet)]` implements it for sub-packets and enums; write it by hand for
/// a layout the derive does not cover.
pub trait Field<'a>: Sized {
    /// Writes the value.
    fn encode(&self, w: &mut Writer<'_>);
    /// Reads the value.
    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError>;
}

/// Parses a decimal unsigned number: digits only, at least one, no sign, within `max`.
fn parse_unsigned(token: &str, max: u64) -> Result<u64, DecodeError> {
    let invalid = DecodeError::new(DecodeErrorKind::InvalidNumber);
    if token.is_empty() {
        return Err(invalid);
    }
    let mut value: u64 = 0;
    for byte in token.bytes() {
        let digit = byte.wrapping_sub(b'0');
        if digit > 9 {
            return Err(invalid);
        }
        value = value
            .checked_mul(10)
            .and_then(|v| v.checked_add(u64::from(digit)))
            .filter(|&v| v <= max)
            .ok_or(invalid)?;
    }
    Ok(value)
}

/// Parses a decimal signed number: an optional `-`, then digits, within `min..=max`.
fn parse_signed(token: &str, min: i64, max: i64) -> Result<i64, DecodeError> {
    let invalid = DecodeError::new(DecodeErrorKind::InvalidNumber);
    match token.strip_prefix('-') {
        Some(digits) => {
            let magnitude = parse_unsigned(digits, min.unsigned_abs())?;
            0_i64.checked_sub_unsigned(magnitude).ok_or(invalid)
        }
        None => {
            let value = parse_unsigned(token, max.unsigned_abs())?;
            i64::try_from(value).map_err(|_| invalid)
        }
    }
}

macro_rules! unsigned_field {
    ($($ty:ty),*) => {$(
        impl Field<'_> for $ty {
            fn encode(&self, w: &mut Writer<'_>) {
                w.push_u64(u64::from(*self));
            }

            fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
                let value = parse_unsigned(r.token()?, u64::from(<$ty>::MAX))?;
                <$ty>::try_from(value).map_err(|_| DecodeError::new(DecodeErrorKind::InvalidNumber))
            }
        }
    )*};
}

macro_rules! signed_field {
    ($($ty:ty),*) => {$(
        impl Field<'_> for $ty {
            fn encode(&self, w: &mut Writer<'_>) {
                w.push_i64(i64::from(*self));
            }

            fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
                let value = parse_signed(r.token()?, i64::from(<$ty>::MIN), i64::from(<$ty>::MAX))?;
                <$ty>::try_from(value).map_err(|_| DecodeError::new(DecodeErrorKind::InvalidNumber))
            }
        }
    )*};
}

unsigned_field!(u8, u16, u32, u64);
signed_field!(i8, i16, i32, i64);

/// `0` or `1`. (The reference server reads anything but `0` as true; this codec refuses other values.)
impl Field<'_> for bool {
    fn encode(&self, w: &mut Writer<'_>) {
        w.push_str(if *self { "1" } else { "0" });
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        match r.token()? {
            "0" => Ok(false),
            "1" => Ok(true),
            _ => Err(DecodeError::new(DecodeErrorKind::InvalidValue)),
        }
    }
}

/// One field of text, borrowed from the line. On a line it is never empty and holds no separator; the encoder must
/// not be given text with spaces (or the separator of its sub-packet), which would shift every later field.
impl<'a> Field<'a> for &'a str {
    fn encode(&self, w: &mut Writer<'_>) {
        debug_assert!(!self.contains(' '), "a text field holds a space: {self:?}");
        w.push_str(self);
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        r.token()
    }
}

/// A trailing optional field: written only when present, read only when the line has a field left.
/// `#[derive(Packet)]` only allows it after every required field.
impl<'a, T: Field<'a>> Field<'a> for Option<T> {
    fn encode(&self, w: &mut Writer<'_>) {
        if let Some(value) = self {
            value.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        if r.is_at_end() {
            Ok(None)
        } else {
            T::decode(r).map(Some)
        }
    }
}

/// The rest of the line (or of the sub-packet) as one text, spaces included: a chat message, an info text. It must
/// be the last field; on a line it is never empty.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rest<'a>(pub &'a str);

impl<'a> Field<'a> for Rest<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        w.push_str(self.0);
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        r.rest()
            .map(Rest)
            .ok_or(DecodeError::new(DecodeErrorKind::UnexpectedEnd))
    }
}

/// A value that may be absent, written in its place as `-1` when it is.
///
/// The common "none" of the protocol: an empty equipment slot, a missing mate. Reading also takes `-`, which the
/// reference server treats the same way.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Nullable<T>(pub Option<T>);

/// Absent.
impl<T> Default for Nullable<T> {
    fn default() -> Self {
        Self(None)
    }
}

/// The text of an absent [`Nullable`].
const NULL: &str = "-1";

impl<'a, T: Field<'a>> Field<'a> for Nullable<T> {
    fn encode(&self, w: &mut Writer<'_>) {
        match &self.0 {
            Some(value) => value.encode(w),
            None => w.push_str(NULL),
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        if matches!(r.peek(), Some(NULL | "-")) {
            r.token()?;
            return Ok(Self(None));
        }
        T::decode(r).map(|value| Self(Some(value)))
    }
}

/// An empty field: two separators in a row on the wire. Writing it writes nothing; reading it reads nothing, since a
/// line reader skips runs of spaces.
///
/// Source: reference server, server list (`NsTeST` starts with one).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Blank;

impl Field<'_> for Blank {
    fn encode(&self, _: &mut Writer<'_>) {}

    fn decode(_: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Ok(Self)
    }
}

/// The codec of a field declared with `#[packet(as = R)]`: the value travels as its representation `R` (an integer,
/// usually), through `From`/`TryFrom`. Typed IDs use it, since they live in a crate that cannot implement [`Field`].
pub mod via {
    use super::{DecodeError, DecodeErrorKind, Field, Nullable, Reader, Writer};

    /// Writes `value` as its representation `R`.
    pub fn encode<'a, R, T>(value: &T, w: &mut Writer<'_>)
    where
        R: Field<'a> + From<T>,
        T: Copy,
    {
        R::from(*value).encode(w);
    }

    /// Reads a representation `R` and converts it; a value `T` refuses is [`DecodeErrorKind::InvalidValue`].
    pub fn decode<'a, R, T>(r: &mut Reader<'a>) -> Result<T, DecodeError>
    where
        R: Field<'a>,
        T: TryFrom<R>,
    {
        T::try_from(R::decode(r)?).map_err(|_| DecodeError::new(DecodeErrorKind::InvalidValue))
    }

    /// Writes a [`Nullable`] whose value travels as `R`.
    pub fn encode_nullable<'a, R, T>(value: &Nullable<T>, w: &mut Writer<'_>)
    where
        R: Field<'a> + From<T>,
        T: Copy,
    {
        Nullable(value.0.map(R::from)).encode(w);
    }

    /// Reads a [`Nullable`] whose value travels as `R`.
    pub fn decode_nullable<'a, R, T>(r: &mut Reader<'a>) -> Result<Nullable<T>, DecodeError>
    where
        R: Field<'a>,
        T: TryFrom<R>,
    {
        match Nullable::<R>::decode(r)?.0 {
            Some(raw) => T::try_from(raw)
                .map(|value| Nullable(Some(value)))
                .map_err(|_| DecodeError::new(DecodeErrorKind::InvalidValue)),
            None => Ok(Nullable(None)),
        }
    }
}
