//! The zero-copy reader of a decoded packet line.

use crate::error::{DecodeError, DecodeErrorKind};

/// Reads the fields of one packet line, or of one sub-packet inside it, as slices of the line: nothing is copied.
///
/// A **line reader** ([`Reader::line`]) splits on spaces like the reference server's parser: runs of spaces count as
/// one, and leading spaces are skipped, so a field is never empty. On the channel, `^` separates fields too
/// ([`Reader::channel_line`]). A **nested reader** ([`Reader::nested`]) splits one field on a single separator
/// (`.` in `1.2.3`, `:` in `a:b`), where an empty element is a real element.
#[derive(Clone, Debug)]
pub struct Reader<'a> {
    rest: &'a str,
    kind: Kind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// Top level of a line; `caret` makes `^` a separator too.
    Line { caret: bool },
    /// Inside a field, split on one byte; `done` once the last element was read.
    Nested { separator: u8, done: bool },
}

impl<'a> Reader<'a> {
    /// A reader of a packet line, where only spaces separate fields (the login server).
    #[must_use]
    pub const fn line(line: &'a str) -> Self {
        Self {
            rest: line,
            kind: Kind::Line { caret: false },
        }
    }

    /// A reader of a channel packet line, where `^` separates fields like a space.
    ///
    /// Source: reference server, channel session (it replaces `^` by a space before parsing).
    #[must_use]
    pub const fn channel_line(line: &'a str) -> Self {
        Self {
            rest: line,
            kind: Kind::Line { caret: true },
        }
    }

    /// A reader of the elements of one field, separated by `separator` (an ASCII byte).
    #[must_use]
    pub const fn nested(field: &'a str, separator: u8) -> Self {
        Self {
            rest: field,
            kind: Kind::Nested { separator, done: false },
        }
    }

    const fn is_line_separator(caret: bool, byte: u8) -> bool {
        byte == b' ' || (caret && byte == b'^')
    }

    /// Skips the separators before the next field of a line reader.
    fn skip_separators(&mut self) {
        if let Kind::Line { caret } = self.kind {
            let start = self
                .rest
                .bytes()
                .position(|b| !Self::is_line_separator(caret, b))
                .unwrap_or(self.rest.len());
            self.rest = self.rest.get(start..).unwrap_or("");
        }
    }

    /// Whether every field has been read.
    #[must_use]
    pub fn is_at_end(&self) -> bool {
        match self.kind {
            Kind::Line { caret } => self.rest.bytes().all(|b| Self::is_line_separator(caret, b)),
            Kind::Nested { done, .. } => done,
        }
    }

    /// The next field, without consuming it.
    #[must_use]
    pub fn peek(&self) -> Option<&'a str> {
        self.clone().next_token()
    }

    /// The next field, or `None` at the end.
    pub fn next_token(&mut self) -> Option<&'a str> {
        match self.kind {
            Kind::Line { caret } => {
                self.skip_separators();
                if self.rest.is_empty() {
                    return None;
                }
                let end = self
                    .rest
                    .bytes()
                    .position(|b| Self::is_line_separator(caret, b))
                    .unwrap_or(self.rest.len());
                let (token, rest) = self.rest.split_at(end);
                self.rest = rest;
                Some(token)
            }
            Kind::Nested { separator, done } => {
                if done {
                    return None;
                }
                match self.rest.bytes().position(|b| b == separator) {
                    Some(end) => {
                        let token = self.rest.get(..end).unwrap_or("");
                        self.rest = self.rest.get(end + 1..).unwrap_or("");
                        Some(token)
                    }
                    None => {
                        self.kind = Kind::Nested { separator, done: true };
                        Some(core::mem::take(&mut self.rest))
                    }
                }
            }
        }
    }

    /// The next field, or [`DecodeErrorKind::UnexpectedEnd`] at the end.
    pub fn token(&mut self) -> Result<&'a str, DecodeError> {
        self.next_token()
            .ok_or(DecodeError::new(DecodeErrorKind::UnexpectedEnd))
    }

    /// Everything not read yet, separators included, from the start of the next field, or `None` at the end; the
    /// reader is then at its end. For a line reader this is the rest of the line, never empty; for a nested reader,
    /// the rest of the field (empty when the field ends with a separator).
    pub fn rest(&mut self) -> Option<&'a str> {
        if self.is_at_end() {
            return None;
        }
        self.skip_separators();
        if let Kind::Nested { separator, .. } = self.kind {
            self.kind = Kind::Nested { separator, done: true };
        }
        Some(core::mem::take(&mut self.rest))
    }

    /// Succeeds when every element of a nested reader was read; a line reader ignores what is left (the client sends
    /// more fields than some packets model, and the reference server ignores them too).
    pub fn finish(&self) -> Result<(), DecodeError> {
        match self.kind {
            Kind::Nested { done: false, .. } => Err(DecodeError::new(DecodeErrorKind::TrailingElements)),
            _ => Ok(()),
        }
    }
}
