//! Decoders: raw BCards (by server id and container, D60), shell lines and cellon lines into [`Effect`]s.
//!
//! Decoding runs at content load and reload, never per hit.

pub(crate) mod bcard;
pub mod cellon;
mod line;
mod row;
pub mod shell;

use core::fmt;

use ids::{CardId, ItemVnum, MonsterVnum, SkillVnum};

use crate::model::{Arg, Effect, Verification};
use crate::raw::{RawBCard, ServerId};

pub use line::{LineRule, LineValue};
pub use row::{Also, Field, Meaning, Row, When};

/// What one slot decodes to: one effect, or two when the sub-type means two things at once (max HP and MP %; two
/// areas with their own values; attack and defence per debuff).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Decoded {
    first: Effect,
    second: Option<Effect>,
}

impl Decoded {
    pub(crate) const fn one(effect: Effect) -> Self {
        Self {
            first: effect,
            second: None,
        }
    }

    pub(crate) const fn two(first: Effect, second: Effect) -> Self {
        Self {
            first,
            second: Some(second),
        }
    }

    /// The main effect.
    #[must_use]
    pub const fn effect(&self) -> &Effect {
        &self.first
    }

    /// Every effect, the main one first.
    pub fn effects(&self) -> impl Iterator<Item = &Effect> {
        core::iter::once(&self.first).chain(self.second.as_ref())
    }

    /// How sure the rule is.
    #[must_use]
    pub const fn status(&self) -> Verification {
        self.first.status
    }

    /// The definitions the effects name: content validation refuses a slot naming one that does not exist.
    pub fn references(&self) -> impl Iterator<Item = Reference> + '_ {
        self.effects()
            .flat_map(|effect| effect.args.both())
            .filter_map(|arg| match arg {
                Arg::Card(card) => Some(Reference::Card(card)),
                Arg::Skill(skill) => Some(Reference::Skill(skill)),
                Arg::Monster(monster) => Some(Reference::Monster(monster)),
                _ => None,
            })
    }
}

/// A definition an effect names.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Reference {
    /// A buff card.
    Card(CardId),
    /// A skill.
    Skill(SkillVnum),
    /// A monster or NPC.
    Monster(MonsterVnum),
    /// An item.
    Item(ItemVnum),
}

impl fmt::Display for Reference {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Card(card) => write!(f, "card {card}"),
            Self::Skill(skill) => write!(f, "skill {skill}"),
            Self::Monster(monster) => write!(f, "monster {monster}"),
            Self::Item(item) => write!(f, "item {item}"),
        }
    }
}

/// Why a slot cannot be decoded: the content is refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DecodeError {
    /// A value the decode table types as a card, skill, monster, race or raid is not a valid number for it, or
    /// scales with the level.
    BadReference {
        /// The server id.
        id: ServerId,
        /// Which value: 1 or 2.
        position: u8,
        /// The value as stored.
        value: i32,
    },
    /// A shell option code the game does not have.
    UnknownShellOption(u8),
    /// A cellon option code the game does not have.
    UnknownCellonOption(u8),
}

impl fmt::Display for DecodeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadReference { id, position, value } => {
                let which = if *position == 1 { "first" } else { "second" };
                write!(f, "bcard {id}: the {which} value {value} is not a valid id")
            }
            Self::UnknownShellOption(code) => write!(f, "unknown shell option {code}"),
            Self::UnknownCellonOption(code) => write!(f, "unknown cellon option {code}"),
        }
    }
}

impl core::error::Error for DecodeError {}

/// Decodes one BCard slot in its container, by its server id: the table's row for `type.n1` or `type.n2` and the
/// container, never the text and never sign arithmetic (D60).
///
/// A sub-type whose meaning no source knows decodes to an inert effect marked [`Verification::Unknown`]; it is not
/// an error (the coverage report counts it).
///
/// # Errors
///
/// [`DecodeError::BadReference`] when a value the row types as an id is not one.
pub fn decode(raw: RawBCard, container: crate::Container) -> Result<Decoded, DecodeError> {
    bcard::row(raw.server_id()).decode(raw, container)
}

/// The decode row of a server id: what the spec's table shows.
#[must_use]
pub fn row(id: ServerId) -> &'static Row {
    bcard::row(id)
}
