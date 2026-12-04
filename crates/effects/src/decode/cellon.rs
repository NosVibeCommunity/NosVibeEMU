//! Cellon lines: a cellon option and its value into an effect, passive while the jewel is worn.
//!
//! Source: the reference server's cellon option list (HP, MP, their recovery, MP cost, critical damage taken).
//! Every rule is assumed until the game says.

use crate::bucket::Bucket as B;
use crate::condition::Condition as C;
use crate::model::{Op, Origin, Verification};
use crate::options::CellonOption;
use crate::stat_id::StatId as S;

use super::line::{LineRule, LineValue as V};
use super::row::Meaning;
use super::{DecodeError, Decoded};

const fn rule(meaning: Meaning, value: V) -> LineRule {
    LineRule {
        meaning,
        value,
        condition: C::None,
        trigger: None,
        status: Verification::Assumed,
    }
}

/// The rule of a cellon option.
#[must_use]
pub const fn rule_of(option: CellonOption) -> LineRule {
    match option {
        CellonOption::Hp => rule(Meaning::Stat(S::HpMaxFlat, Op::Add), V::Amount),
        CellonOption::Mp => rule(Meaning::Stat(S::MpMaxFlat, Op::Add), V::Amount),
        CellonOption::HpRecovery => rule(Meaning::Stat(S::HpRegenFlat, Op::Add), V::Amount),
        CellonOption::MpRecovery => rule(Meaning::Stat(S::MpRegenFlat, Op::Add), V::Amount),
        CellonOption::MpCost => rule(Meaning::Stat(S::MpCostPct, Op::Add), V::Less),
        CellonOption::CritDamageReceived => rule(Meaning::Damage(B::PhysicalCritDamageReceived, Op::Add), V::Less),
    }
}

/// Decodes a cellon line.
#[must_use]
pub fn decode(option: CellonOption, value: i32) -> Decoded {
    Decoded::one(rule_of(option).effect(value, Origin::Cellon { option, value }))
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
