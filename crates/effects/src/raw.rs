//! Raw BCards as the client stores them, and the server ids they decode by.
//!
//! Source: the owner's BCard catalogue §0 (how values are stored), checked against the reference server's loaders.

use core::fmt;

/// A BCard type and sub-type, as the client numbers them (both from 1).
///
/// The client's table has 132 types; types 1–131 have five sub-types, type 85 a sixth the client never reads, and
/// type 132 one: 657 sub-types in all (catalogue, summary).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct BCardId {
    kind: u8,
    sub: u8,
}

impl BCardId {
    /// The client's highest type.
    pub const TYPES: u8 = 132;
    /// The number of sub-types in the client's table.
    pub const COUNT: usize = 657;

    /// The sub-type `sub` of type `kind`, if the client's table has it.
    #[must_use]
    pub const fn new(kind: u8, sub: u8) -> Option<Self> {
        if sub >= 1 && sub <= Self::sub_types(kind) {
            Some(Self { kind, sub })
        } else {
            None
        }
    }

    /// How many sub-types type `kind` has in the client's table (0 for a type it does not have).
    #[must_use]
    pub const fn sub_types(kind: u8) -> u8 {
        match kind {
            85 => 6,
            132 => 1,
            1..=131 => 5,
            _ => 0,
        }
    }

    /// The type (1–132).
    #[must_use]
    pub const fn kind(self) -> u8 {
        self.kind
    }

    /// The sub-type (from 1).
    #[must_use]
    pub const fn sub(self) -> u8 {
        self.sub
    }

    /// The position in the client's table, 0 to 656, in type then sub-type order.
    #[must_use]
    pub const fn index(self) -> usize {
        let before = (self.kind as usize - 1) * 5 + if self.kind > 85 { 1 } else { 0 };
        before + self.sub as usize - 1
    }

    /// The sub-type at a position of the client's table.
    #[must_use]
    pub const fn from_index(index: usize) -> Option<Self> {
        if index >= Self::COUNT {
            return None;
        }
        // Types 1–85 take 425 + 1 positions (85 has six), then five each, then 132's one.
        let (kind, sub) = if index < 84 * 5 {
            (index / 5 + 1, index % 5 + 1)
        } else if index < 84 * 5 + 6 {
            (85, index - 84 * 5 + 1)
        } else {
            let rest = index - (84 * 5 + 6);
            (rest / 5 + 86, rest % 5 + 1)
        };
        Self::new(kind as u8, sub as u8)
    }

    /// Every sub-type of the client's table, in order.
    pub fn all() -> impl Iterator<Item = Self> {
        (0..Self::COUNT).filter_map(Self::from_index)
    }
}

impl fmt::Display for BCardId {
    /// `3.1`: type and sub-type, as the content writes them.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}", self.kind, self.sub)
    }
}

/// Which of a sub-type's two server ids a stored value selects: `x1` for a first value of 0 or more, `x2` for a
/// negative one.
///
/// The client shows the sub-type's negative text for `x2`, and that text often means something else than the
/// positive one (catalogue §0, §4.1), so `x2` is decoded by its own row, never as "minus `x1`".
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Sign {
    /// `x1`: the stored first value is 0 or more.
    X1,
    /// `x2`: the stored first value is negative.
    X2,
}

impl Sign {
    /// The sign a stored first value selects.
    #[must_use]
    pub const fn of(first: i32) -> Self {
        if first < 0 { Self::X2 } else { Self::X1 }
    }
}

/// A server id: a sub-type and the sign of its stored first value (`type.n1` or `type.n2`, catalogue §0). The decode
/// table has exactly one row per server id: 1,314.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ServerId {
    bcard: BCardId,
    sign: Sign,
}

impl ServerId {
    /// The number of server ids: two per sub-type.
    pub const COUNT: usize = BCardId::COUNT * 2;

    /// The server id of a sub-type and sign.
    #[must_use]
    pub const fn new(bcard: BCardId, sign: Sign) -> Self {
        Self { bcard, sign }
    }

    /// The sub-type.
    #[must_use]
    pub const fn bcard(self) -> BCardId {
        self.bcard
    }

    /// The sign.
    #[must_use]
    pub const fn sign(self) -> Sign {
        self.sign
    }

    /// The position in the decode table, 0 to 1,313: sub-types in order, `x1` before `x2`.
    #[must_use]
    pub const fn index(self) -> usize {
        self.bcard.index() * 2 + if matches!(self.sign, Sign::X2) { 1 } else { 0 }
    }

    /// The server id at a position of the decode table.
    #[must_use]
    pub const fn from_index(index: usize) -> Option<Self> {
        match BCardId::from_index(index / 2) {
            Some(bcard) => Some(Self {
                bcard,
                sign: if index.is_multiple_of(2) { Sign::X1 } else { Sign::X2 },
            }),
            None => None,
        }
    }

    /// Every server id, in table order.
    pub fn all() -> impl Iterator<Item = Self> {
        (0..Self::COUNT).filter_map(Self::from_index)
    }
}

impl fmt::Display for ServerId {
    /// `25.11` / `25.12`: type, then sub-type × 10 + 1 or 2, as the catalogue and the reference server write them.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let x = match self.sign {
            Sign::X1 => 1,
            Sign::X2 => 2,
        };
        write!(f, "{}.{}{}", self.bcard.kind, self.bcard.sub, x)
    }
}

/// How a stored value scales: the remainder of the stored number divided by 4 (catalogue §0).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Scale {
    /// The value as it is.
    Flat,
    /// The value × the level (the caster's for a buff, the holder's for an item, passive or skill).
    Level,
    /// The level ÷ the value.
    LevelDiv,
}

impl Scale {
    /// The name the content writes (`scale = "level"`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Flat => "flat",
            Self::Level => "level",
            Self::LevelDiv => "level_div",
        }
    }

    /// The scale of a content name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        [Self::Flat, Self::Level, Self::LevelDiv]
            .into_iter()
            .find(|scale| scale.name() == name)
    }

    /// Splits a number as the client stores it (×4, the scale in the remainder) into its value, with the stored
    /// sign, and its scale. `None` for a remainder of 3, which no scale has.
    ///
    /// Source: the reference server's loaders: the value is `|floor(stored / 4)|`; the remainder taken with the sign
    /// of the stored number is the scale, −1 and −3 reading as `Level` and −2 as `LevelDiv` (catalogue §0).
    #[must_use]
    pub const fn split_stored(stored: i32) -> Option<(i32, Self)> {
        let magnitude = stored.div_euclid(4).unsigned_abs() as i32;
        let scale = match stored % 4 {
            0 => Self::Flat,
            1 | -1 | -3 => Self::Level,
            2 | -2 => Self::LevelDiv,
            _ => return None,
        };
        Some((if stored < 0 { -magnitude } else { magnitude }, scale))
    }
}

/// One effect slot as the content holds it: the sub-type, the two values with the client's sign (the stored numbers
/// divided by 4), and how each scales.
///
/// The client scales each value separately (the reference server reads a scale per value); the sign of `first`
/// selects the server id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RawBCard {
    /// Type and sub-type.
    pub id: BCardId,
    /// The first value; negative selects `x2`.
    pub first: i32,
    /// The second value.
    pub second: i32,
    /// How the first value scales.
    pub first_scale: Scale,
    /// How the second value scales.
    pub second_scale: Scale,
}

impl RawBCard {
    /// A slot whose values do not scale.
    #[must_use]
    pub const fn flat(id: BCardId, first: i32, second: i32) -> Self {
        Self {
            id,
            first,
            second,
            first_scale: Scale::Flat,
            second_scale: Scale::Flat,
        }
    }

    /// The server id the slot decodes by.
    #[must_use]
    pub const fn server_id(&self) -> ServerId {
        ServerId::new(self.id, Sign::of(self.first))
    }
}
