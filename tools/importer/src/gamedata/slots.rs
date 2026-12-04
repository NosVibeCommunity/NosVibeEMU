//! A BCard slot as the client stores it, and as the content writes it (`docs/spec/content/format.md` §2, "Effects";
//! `docs/spec/content/import.md` §3).
//!
//! The client stores a type (1-132; 0 or -1 for an empty slot), a 0-based sub-type and two values times 4 whose
//! remainder is the scaling. The content writes `"<type>.<sub-type + 1>"`, each value divided by 4 with the client's
//! sign and its scale (`effects::Scale::split_stored`, catalogue §0). A stored value is written back as
//! `4 × value + r` (r: 0 flat, 1 level, 2 level ÷ value): a stored value that does not come back so (a positive
//! remainder of 3, or a negative value whose remainder is not 0, -3 or -2 as the client writes them) keeps its row.

use content::effects::{BCardId, Scale};
use content::{Name, ScaleName};

/// A slot as stored: type, 0-based sub-type, the two values, the cast type.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stored {
    /// The type; 0 or -1: no effect.
    pub kind: i64,
    /// The 0-based sub-type.
    pub sub: i64,
    /// The first value, ×4 with the scale in the remainder.
    pub first: i64,
    /// The second value, the same way.
    pub second: i64,
    /// The cast type.
    pub cast: i64,
}

/// A slot as the content writes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Written {
    /// `"<type>.<sub-type>"`.
    pub bcard: String,
    /// The first value, divided by 4, with the client's sign.
    pub first: i32,
    /// The second value.
    pub second: i32,
    /// The first value's scale (`None`: flat).
    pub scale: ScaleName,
    /// The second value's scale.
    pub second_scale: ScaleName,
    /// The cast type.
    pub cast: u8,
}

/// What a stored slot becomes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Slot {
    /// An empty slot: type 0 or -1 with every other value 0 (both mean no effect to the client's tools and the
    /// reference server; which of the two the file writes is not kept).
    Empty,
    /// A slot the content writes; `exact` is false when writing it back does not give the stored values.
    Effect {
        /// The written slot.
        written: Written,
        /// Whether it is written exactly.
        exact: bool,
    },
    /// A slot the content cannot write (a type or sub-type outside the client's table, a value that does not split, an
    /// empty type with values): its row is kept.
    Unwritable,
}

/// What a stored slot becomes.
#[must_use]
pub fn convert(stored: Stored) -> Slot {
    if matches!(stored.kind, 0 | -1) {
        let blank = stored
            == Stored {
                kind: stored.kind,
                ..Stored::default()
            };
        // An empty slot that holds values: they have no meaning without a type, so its row keeps them.
        return if blank { Slot::Empty } else { Slot::Unwritable };
    }
    let id = u8::try_from(stored.kind)
        .ok()
        .zip(stored.sub.checked_add(1).and_then(|sub| u8::try_from(sub).ok()))
        .and_then(|(kind, sub)| BCardId::new(kind, sub));
    let (Some(id), Some((first, first_scale)), Some((second, second_scale)), Ok(cast)) =
        (id, split(stored.first), split(stored.second), u8::try_from(stored.cast))
    else {
        return Slot::Unwritable;
    };
    let exact = join(first, first_scale) == stored.first && join(second, second_scale) == stored.second;
    Slot::Effect {
        written: Written {
            bcard: format!("{}.{}", id.kind(), id.sub()),
            first,
            second,
            scale: named(first_scale),
            second_scale: named(second_scale),
            cast,
        },
        exact,
    }
}

/// The stored form of a written slot (what [`convert`] reads back to it).
#[must_use]
pub fn stored(written: &Written) -> Stored {
    let (kind, sub) = written.bcard.split_once('.').unwrap_or(("0", "1"));
    Stored {
        kind: kind.parse().unwrap_or(0),
        sub: sub.parse::<i64>().unwrap_or(1) - 1,
        first: join(written.first, scale_of(written.scale)),
        second: join(written.second, scale_of(written.second_scale)),
        cast: i64::from(written.cast),
    }
}

fn split(stored: i64) -> Option<(i32, Scale)> {
    Scale::split_stored(i32::try_from(stored).ok()?)
}

fn join(value: i32, scale: Scale) -> i64 {
    let remainder = match scale {
        Scale::Flat => 0,
        Scale::Level => 1,
        Scale::LevelDiv => 2,
    };
    i64::from(value) * 4 + remainder
}

const fn named(scale: Scale) -> ScaleName {
    match scale {
        Scale::Flat => None,
        other => Some(Name(other)),
    }
}

fn scale_of(scale: ScaleName) -> Scale {
    scale.map_or(Scale::Flat, |Name(scale)| scale)
}
