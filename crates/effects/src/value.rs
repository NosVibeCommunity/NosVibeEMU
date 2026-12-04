//! Values of decoded effects, resolved with a level when the effect becomes active.

use crate::raw::Scale;

/// A decoded value. Level-scaled values are resolved when the effect becomes active: with the caster's level for a
/// buff, the holder's for an item, a passive or a skill (catalogue §0; plan §8.4).
///
/// The sign is the decoded meaning's (a decrease is negative), never the stored sign: the stored sign only selects
/// the server id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Value {
    /// The value as it is.
    Flat(i32),
    /// The value × the level.
    PerLevel(i32),
    /// The level ÷ the value (rounded toward zero; 0 when the value is 0), with the value's sign.
    LevelDiv(i32),
}

impl Value {
    /// A value of `amount` with a stored scale.
    #[must_use]
    pub const fn new(amount: i32, scale: Scale) -> Self {
        match scale {
            Scale::Flat => Self::Flat(amount),
            Scale::Level => Self::PerLevel(amount),
            Scale::LevelDiv => Self::LevelDiv(amount),
        }
    }

    /// The number as decoded, before any level.
    #[must_use]
    pub const fn amount(self) -> i32 {
        match self {
            Self::Flat(amount) | Self::PerLevel(amount) | Self::LevelDiv(amount) => amount,
        }
    }

    /// Whether the value depends on a level.
    #[must_use]
    pub const fn scales(self) -> bool {
        !matches!(self, Self::Flat(_))
    }

    /// The same value with the opposite sign.
    #[must_use]
    pub const fn negated(self) -> Self {
        match self {
            Self::Flat(amount) => Self::Flat(amount.saturating_neg()),
            Self::PerLevel(amount) => Self::PerLevel(amount.saturating_neg()),
            Self::LevelDiv(amount) => Self::LevelDiv(amount.saturating_neg()),
        }
    }

    /// The value at a level. Saturates instead of overflowing.
    ///
    /// Source: reference server, `FirstDataValue` (level × value; level ÷ value, 0 for a value of 0).
    #[must_use]
    pub const fn resolve(self, level: u16) -> i32 {
        let level = level as i32;
        match self {
            Self::Flat(amount) => amount,
            Self::PerLevel(amount) => amount.saturating_mul(level),
            Self::LevelDiv(0) => 0,
            Self::LevelDiv(amount) => {
                let quotient = level / amount.saturating_abs();
                if amount < 0 { -quotient } else { quotient }
            }
        }
    }
}
