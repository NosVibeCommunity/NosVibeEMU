//! Errors of packet decoding and framing.

use core::fmt;

/// Why a packet line could not be decoded into a typed packet.
///
/// Small and `Copy`: decoding fails often on hostile input, so an error must cost nothing to build. `field` names the
/// innermost field that failed, for logs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DecodeError {
    kind: DecodeErrorKind,
    field: &'static str,
}

/// What went wrong while decoding.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DecodeErrorKind {
    /// The line ended before a required field.
    UnexpectedEnd,
    /// A numeric field is not a decimal number of its type (empty, not digits, or out of range).
    InvalidNumber,
    /// A field holds a value its type does not allow (an unknown enum number, a boolean other than `0`/`1`, ...).
    InvalidValue,
    /// A sub-packet has more elements than its fields.
    TrailingElements,
    /// The line does not start with the header of the expected packet.
    WrongHeader,
}

impl DecodeError {
    /// An error of this kind, not yet tied to a field.
    #[must_use]
    pub const fn new(kind: DecodeErrorKind) -> Self {
        Self { kind, field: "" }
    }

    /// What went wrong.
    #[must_use]
    pub const fn kind(&self) -> DecodeErrorKind {
        self.kind
    }

    /// The innermost field that failed, or `""` when the error is not tied to a field.
    #[must_use]
    pub const fn field(&self) -> &'static str {
        self.field
    }

    /// Ties the error to `field`, unless an inner field already claimed it.
    #[must_use]
    pub const fn in_field(self, field: &'static str) -> Self {
        if self.field.is_empty() {
            Self { kind: self.kind, field }
        } else {
            self
        }
    }
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let what = match self.kind {
            DecodeErrorKind::UnexpectedEnd => "missing field",
            DecodeErrorKind::InvalidNumber => "invalid number",
            DecodeErrorKind::InvalidValue => "invalid value",
            DecodeErrorKind::TrailingElements => "too many elements",
            DecodeErrorKind::WrongHeader => "wrong header",
        };
        if self.field.is_empty() {
            f.write_str(what)
        } else {
            write!(f, "{what} in `{}`", self.field)
        }
    }
}

impl core::error::Error for DecodeError {}

/// Why a stream of encrypted bytes could not be cut into packets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FrameError {
    /// More bytes arrived without a packet end than the decoder's limit allows. The connection should be closed:
    /// the peer is broken or hostile, and the stream cannot be resynchronised.
    TooLong {
        /// The decoder's limit in bytes.
        limit: usize,
    },
}

impl fmt::Display for FrameError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::TooLong { limit } => write!(f, "no packet end within {limit} bytes"),
        }
    }
}

impl core::error::Error for FrameError {}
