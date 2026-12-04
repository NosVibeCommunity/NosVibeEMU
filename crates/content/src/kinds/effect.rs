//! Effect slots as the content writes them: a client BCard, `{ bcard = "3.1", first = 20, second = 0, scale = "level",
//! cast = 1 }` (`docs/spec/content/format.md` §2, "Effects"; plan D57), and the slot as a definition holds it: the raw
//! BCard and what it decodes to in its container (D58: decoded when its file is read, never per hit).
//!
//! The client stores a BCard as a type, a 0-based sub-type and two values times 4 whose remainder is the scaling; the
//! content writes the sub-type 1-based, the values divided by 4 with the client's sign (a negative `first` selects the
//! sub-type's negative meaning and text: the server id `x2`) and the remainders as `scale` and `second_scale`.
//! Source: the owner's BCard catalogue §0; reference server, its item, card, skill and monster readers.

use crate::kinds::names::{Name, Named};
use crate::problem::{Location, Problem, Reason};
use effects::{BCardId, Container, Coverage, DecodeError, Decoded, RawBCard, Reference, Scale};
use serde::{Deserialize, Serialize};

impl Named for Scale {
    const WHAT: &'static str = "a scale (flat, level, level_div)";
    const ALL: &'static [Self] = &[Self::Flat, Self::Level, Self::LevelDiv];
    fn name(self) -> &'static str {
        Self::name(self)
    }
}

/// A scale as a document field; absent is `flat`.
pub type ScaleName = Option<Name<Scale>>;

/// A BCard of an item or a skill as written: `{ bcard, first, second, scale, second_scale, cast }`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct EffectDoc {
    /// `"<type>.<sub-type>"`.
    pub bcard: String,
    /// The first value, the stored value divided by 4, with the client's sign.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub first: i32,
    /// The second value, the same way.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub second: i32,
    /// How the first value scales; `flat` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: ScaleName,
    /// How the second value scales; `flat` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_scale: ScaleName,
    /// The slot's cast type (0 self, 1 on attack, 2 on defence, 3 all around, 4 target and self, 5 one use).
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub cast: u8,
}

impl EffectDoc {
    /// A slot of these values, flat, cast 0.
    #[must_use]
    pub fn new(bcard: &str, first: i32, second: i32) -> Self {
        Self {
            bcard: bcard.to_owned(),
            first,
            second,
            scale: None,
            second_scale: None,
            cast: 0,
        }
    }
}

/// A BCard of a buff card as written: `{ bcard, first, second, scale, second_scale, interval, chance }`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CardEffectDoc {
    /// `"<type>.<sub-type>"`.
    pub bcard: String,
    /// The first value (as [`EffectDoc::first`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub first: i32,
    /// The second value.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub second: i32,
    /// How the first value scales.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: ScaleName,
    /// How the second value scales.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_scale: ScaleName,
    /// The slot's interval as the client stores it (the effect repeats while the card runs); 0: none.
    #[serde(default, skip_serializing_if = "is_zero_u16")]
    pub interval: u16,
    /// The slot's chance as the client stores it; 0 on nearly every slot.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub chance: i32,
}

/// A BCard of a monster as written: `{ slot, bcard, first, second, scale, second_scale, cast }`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MonsterEffectDoc {
    /// Its slot in the client's row, from 1 (`basic_effects`: 1–10, odd on attack, even when attacked;
    /// `card_effects`: 1–4; `mode_effects`: 1–5).
    pub slot: u8,
    /// `"<type>.<sub-type>"`.
    pub bcard: String,
    /// The first value (as [`EffectDoc::first`]).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub first: i32,
    /// The second value.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub second: i32,
    /// How the first value scales.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: ScaleName,
    /// How the second value scales.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_scale: ScaleName,
    /// The slot's cast type.
    #[serde(default, skip_serializing_if = "is_zero_u8")]
    pub cast: u8,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if takes a reference"
)]
const fn is_zero(value: &i32) -> bool {
    *value == 0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if takes a reference"
)]
const fn is_zero_u8(value: &u8) -> bool {
    *value == 0
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if takes a reference"
)]
const fn is_zero_u16(value: &u16) -> bool {
    *value == 0
}

/// A sub-type of its written form `"<type>.<sub-type>"`, decimal without signs or leading zeros, in the client's table
/// (types 1–132; sub-types 1–5, 6 for type 85, 1 for type 132: `effects::BCardId`).
#[must_use]
pub fn parse_bcard(text: &str) -> Option<BCardId> {
    let (kind, sub) = text.split_once('.')?;
    let number = |part: &str| {
        let canonical = !part.is_empty()
            && part.bytes().all(|byte| byte.is_ascii_digit())
            && (part == "0" || !part.starts_with('0'));
        canonical.then(|| part.parse::<u8>().ok()).flatten()
    };
    BCardId::new(number(kind)?, number(sub)?)
}

/// The raw BCard of a written slot.
pub(crate) fn raw(bcard: &str, first: i32, second: i32, scale: ScaleName, second_scale: ScaleName) -> Option<RawBCard> {
    Some(RawBCard {
        id: parse_bcard(bcard)?,
        first,
        second,
        first_scale: scale.map_or(Scale::Flat, |Name(scale)| scale),
        second_scale: second_scale.map_or(Scale::Flat, |Name(scale)| scale),
    })
}

/// One effect slot of a definition: the raw BCard, its cast type as stored, and what it decodes to in its container.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    /// The BCard as written.
    pub raw: RawBCard,
    /// The slot's cast type as stored.
    pub cast: u8,
    /// What it decodes to.
    pub decoded: Decoded,
}

impl Slot {
    /// The definitions the slot names (content validation checks they exist).
    pub fn references(&self) -> impl Iterator<Item = Reference> + '_ {
        self.decoded.references()
    }
}

/// Decodes a written slot in its container and counts it, or lists why it cannot be (`field` names it).
pub(crate) fn slot(
    written: (&str, i32, i32, ScaleName, ScaleName),
    cast: u8,
    container: Container,
    location: &Location,
    field: &'static str,
    coverage: &mut Coverage,
    problems: &mut Vec<Problem>,
) -> Option<Slot> {
    let (bcard, first, second, scale, second_scale) = written;
    let Some(raw) = raw(bcard, first, second, scale, second_scale) else {
        problems.push(Problem::new(location.field(field), Reason::BCard(bcard.to_owned())));
        return None;
    };
    match effects::decode(raw, container) {
        Ok(decoded) => {
            coverage.count(raw.server_id());
            Some(Slot { raw, cast, decoded })
        }
        Err(error) => {
            problems.push(Problem::new(location.field(field), Reason::Decode(decode_text(error))));
            None
        }
    }
}

/// A decoder's refusal, as a problem's text.
pub(crate) fn decode_text(error: DecodeError) -> String {
    error.to_string()
}
