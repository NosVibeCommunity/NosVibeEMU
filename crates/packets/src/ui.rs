//! Interface packets shared by every screen.

use std::borrow::Cow;

use proto::{DecodeError, DecodeErrorKind, Field, Reader, Rest, Writer};
use proto_derive::Packet;

use crate::chat::ChatText;

/// `info`, server to client: a dialog with a message, closed with OK. The character screen answers every refused
/// creation or deletion with one.
///
/// Source: reference server, info packet.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "info")]
pub struct Info<'a> {
    /// The text shown, in the client's language.
    pub message: Rest<'a>,
}

impl<'a> Info<'a> {
    /// The dialog showing `text`.
    #[must_use]
    pub const fn new(text: &'a str) -> Self {
        Self { message: Rest(text) }
    }
}

/// `modal <type> <message>`, server to client: a message box (`1`: closed with OK).
///
/// Source: reference server, the modal packet (its type: `0` cancel, `1` confirm).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "modal")]
pub struct Modal<'a> {
    /// `1`: closed with OK.
    pub kind: u8,
    /// The text shown.
    pub message: ChatText<'a>,
}

/// The packet a dialog sends back when the player answers: `#<header>^<argument>^...` (the client sends it as a
/// line with `^` between the fields, and the dispatcher drops the `#`).
///
/// Source: reference server, question and dialog generators (`#` and the packet with its spaces as `^`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DialogAnswer<'a> {
    /// The answer's header.
    pub header: &'a str,
    /// Its arguments.
    pub arguments: Cow<'a, [i64]>,
}

impl<'a> Field<'a> for DialogAnswer<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        debug_assert!(
            !self.header.contains([' ', '^']),
            "a dialog answer's header: {:?}",
            self.header
        );
        w.push_str("#");
        w.push_str(self.header);
        for argument in self.arguments.iter() {
            w.separator(b'^');
            argument.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let invalid = DecodeError::new(DecodeErrorKind::InvalidValue);
        let token = r.token()?.strip_prefix('#').ok_or(invalid)?;
        let mut parts = Reader::nested(token, b'^');
        let header = parts.token()?;
        if header.is_empty() {
            return Err(invalid);
        }
        let mut arguments = Vec::new();
        while !parts.is_at_end() {
            arguments.push(i64::decode(&mut parts)?);
        }
        Ok(Self {
            header,
            arguments: Cow::Owned(arguments),
        })
    }
}

/// `qna`, server to client: a question with Yes and No; Yes sends `answer` back.
///
/// Source: reference server, question packet (wearing an item that binds asks first: `#wear^<slot>^0^1`).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "qna")]
pub struct Question<'a> {
    /// What Yes sends.
    pub answer: DialogAnswer<'a>,
    /// The question, in the client's language.
    pub message: ChatText<'a>,
}

/// `dlg`, server to client: a dialog whose Yes and No each send a packet back.
///
/// Source: reference server, dialog packet (destroying an item asks twice: `b_i`).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "dlg")]
pub struct Dialog<'a> {
    /// What Yes sends.
    pub yes: DialogAnswer<'a>,
    /// What No sends.
    pub no: DialogAnswer<'a>,
    /// The question, in the client's language.
    pub message: ChatText<'a>,
}
