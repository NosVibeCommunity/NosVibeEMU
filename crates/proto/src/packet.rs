//! The packet traits, which `#[derive(Packet)]` implements.

use alloc::string::String;

use crate::error::{DecodeError, DecodeErrorKind};
use crate::reader::Reader;
use crate::writer::Writer;

/// An ordered group of fields: the body of a packet, the elements of a sub-packet, or a line without a header (the
/// channel handshake).
pub trait Fields<'a>: Sized {
    /// Writes the fields with their separators between them (none before the first or after the last).
    fn encode_fields(&self, w: &mut Writer<'_>);
    /// Reads the fields in order.
    fn decode_fields(r: &mut Reader<'a>) -> Result<Self, DecodeError>;
}

/// A packet: a header followed by its fields, separated by spaces.
pub trait Packet<'a>: Fields<'a> {
    /// The first word of the line, which names the packet.
    const HEADER: &'static str;

    /// Writes the header and the fields.
    fn encode(&self, w: &mut Writer<'_>) {
        w.push_str(Self::HEADER);
        let before = w.len();
        w.separator(b' ');
        let fields = w.len();
        self.encode_fields(w);
        // A packet without fields (or whose optional fields are all absent) ends with its header.
        if w.len() == fields {
            w.truncate(before);
        }
    }

    /// Reads the fields of a line whose header was already read.
    fn decode_body(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        Self::decode_fields(r)
    }
}

/// Writes `packet` (header and fields) into `out`, after what it already holds.
pub fn encode_into<'a, P: Packet<'a>>(packet: &P, out: &mut String) {
    packet.encode(&mut Writer::new(out));
}

/// Reads a whole login-server line as packet `P`: its header must be `P::HEADER`.
pub fn decode_line<'a, P: Packet<'a>>(line: &'a str) -> Result<P, DecodeError> {
    let mut r = Reader::line(line);
    if r.token()? != P::HEADER {
        return Err(DecodeError::new(DecodeErrorKind::WrongHeader));
    }
    P::decode_body(&mut r)
}
