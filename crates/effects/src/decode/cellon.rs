//! Cellon lines: a cellon option and its value into effects.

use crate::model::{Args, Effect, EffectKind, Inert, Origin, Stacking, Verification};
use crate::{Activation, CellonOption, Condition};

use super::{DecodeError, Decoded};

/// Decodes a cellon line. Placeholder until the mapping lands: every option decodes as unknown.
#[must_use]
pub fn decode(option: CellonOption, value: i32) -> Decoded {
    Decoded::one(Effect {
        what: EffectKind::Inert(Inert::Unknown),
        when: Activation::Passive,
        condition: Condition::None,
        stacking: Stacking::Sum,
        status: Verification::Unknown,
        args: Args::NONE,
        origin: Origin::Cellon { option, value },
    })
}

/// Decodes a cellon line by the option's game code.
///
/// # Errors
///
/// [`DecodeError::UnknownCellonOption`] for a code the game does not have.
pub fn decode_code(code: u8, value: i32) -> Result<Decoded, DecodeError> {
    CellonOption::from_code(code)
        .map(|option| decode(option, value))
        .ok_or(DecodeError::UnknownCellonOption(code))
}
