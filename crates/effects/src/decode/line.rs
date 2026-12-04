//! Shared form of the shell and cellon tables: one rule per option, the line's value in one typed place.

use crate::action::TriggerEvent;
use crate::condition::Condition;
use crate::model::{Activation, Arg, Args, Effect, EffectKind, Origin, Stacking, Verification};
use crate::value::Value;

use super::row::Meaning;

/// What a line's value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum LineValue {
    /// The amount.
    Amount,
    /// The amount, as a decrease.
    Less,
    /// A chance in percent; the rule's fixed amount is the size (0 for none: the action has no size).
    Chance(i32),
}

/// The rule of one option.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct LineRule {
    /// What it does.
    pub meaning: Meaning,
    /// What the line's value is.
    pub value: LineValue,
    /// When it counts.
    pub condition: Condition,
    /// The event it fires on; `None` for passive while worn.
    pub trigger: Option<TriggerEvent>,
    /// How sure the rule is.
    pub status: Verification,
}

impl LineRule {
    /// The effect of a line with this rule.
    pub(crate) fn effect(self, value: i32, origin: Origin) -> Effect {
        let magnitude = Value::Flat(i32::try_from(value.unsigned_abs()).unwrap_or(i32::MAX));
        let args = match self.value {
            LineValue::Amount => Args {
                first: Arg::Amount(magnitude),
                second: Arg::None,
            },
            LineValue::Less => Args {
                first: Arg::Amount(magnitude.negated()),
                second: Arg::None,
            },
            LineValue::Chance(0) => Args {
                first: Arg::Chance(magnitude),
                second: Arg::None,
            },
            LineValue::Chance(size) => Args {
                first: Arg::Chance(magnitude),
                second: Arg::Amount(Value::Flat(size)),
            },
        };
        let amount = args.amount().unwrap_or(Value::Flat(0));
        let what = match self.meaning {
            Meaning::Stat(stat, op) => EffectKind::Stat {
                stat,
                op,
                value: amount,
            },
            Meaning::Damage(bucket, op) => EffectKind::Damage {
                bucket,
                op,
                value: amount,
            },
            Meaning::Proc(action) => EffectKind::Proc {
                chance: match self.value {
                    LineValue::Chance(_) => magnitude,
                    _ => Value::Flat(100),
                },
                action,
            },
            Meaning::State(flag) => EffectKind::State(flag),
            Meaning::Special(special) => EffectKind::Special(special),
            Meaning::Inert(why) => EffectKind::Inert(why),
        };
        let stacking = match self.meaning {
            Meaning::Stat(..) | Meaning::Damage(..) => Stacking::Sum,
            _ => Stacking::UniquePerSource,
        };
        Effect {
            what,
            when: self.trigger.map_or(Activation::Passive, Activation::Trigger),
            condition: self.condition,
            stacking,
            status: self.status,
            args,
            origin,
        }
    }
}
