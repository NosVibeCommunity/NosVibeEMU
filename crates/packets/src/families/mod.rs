//! Families (D163, D164; `docs/spec/families/families.md`, `warehouse.md`): what the family window and the `%`
//! commands send ([`requests`]), what the window draws ([`window`]) and the family warehouse ([`stash`]). The
//! prompts are the shared `qna` and `dlg` ([`crate::ui`]); family chat is `spk` ([`crate::groups::GroupSpeak`] with
//! [`FAMILY_SPEAK`]) and `say 1 -1` ([`crate::chat::Speech`]).
//!
//! Source: reference servers, the family packets and generators (research 2 §1.3, §1.4), the client's verified layouts
//! where they differ (`gmbr` has no stray `)` in its join date).

pub mod requests;
pub mod stash;
pub mod window;

use proto::{DecodeError, DecodeErrorKind, Field, Reader, Writer};

/// The speak type of a family chat line (`spk 1 <id> 1 <name> <text>`).
///
/// Source: reference servers, the speak type enum (`Family` = 1).
pub const FAMILY_SPEAK: u8 = 1;

/// Items one after the other, separated by spaces; none writes nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct List<T>(pub Vec<T>);

impl<'a, T: Field<'a>> Field<'a> for List<T> {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, entry) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            entry.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let mut entries = Vec::new();
        while !r.is_at_end() {
            entries.push(T::decode(r)?);
        }
        Ok(Self(entries))
    }
}

/// A text written as one field: its spaces as the byte the client shows as one (`0x0B`, the references' history and
/// quote encoding), never empty (`-` for none).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Word(pub String);

impl Word {
    /// The text `text` as one field.
    #[must_use]
    pub fn of(text: &str) -> Self {
        if text.is_empty() {
            return Self("-".to_owned());
        }
        // Spaces as the client's own; a `|` would split an entry, a line end the packet: both dropped.
        Self(
            text.chars()
                .filter(|c| !matches!(c, '|' | '\n' | '\r'))
                .map(|c| if c == ' ' { '\u{b}' } else { c })
                .collect(),
        )
    }
}

impl Field<'_> for Word {
    fn encode(&self, w: &mut Writer<'_>) {
        w.push_str(&self.0);
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let token = r.token()?;
        if token.is_empty() {
            return Err(DecodeError::new(DecodeErrorKind::InvalidValue));
        }
        Ok(Self(token.to_owned()))
    }
}
