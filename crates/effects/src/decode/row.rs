//! The form of a decode-table row, and how a row and a container make an effect.
//!
//! A row says what one server id means (kind, stat or bucket, action), what each stored value is (amount, chance,
//! card, ...), when it acts in each container, its condition, stacking and verification. Moving a bonus to another
//! bucket or kind is one line of the table (plan §8.3).

use ids::{CardId, MonsterVnum, SkillVnum};

use crate::action::{Action, Party, SpecialId, TriggerEvent};
use crate::bucket::Bucket;
use crate::condition::Condition;
use crate::container::{CastType, Container, WornSide};
use crate::model::{Activation, Arg, Args, CastTarget, Effect, EffectKind, Inert, Op, Origin, Stacking, Verification};
use crate::raw::{RawBCard, Scale, ServerId};
use crate::stat_id::StatId;
use crate::state::StateFlag;
use crate::value::Value;

use super::{DecodeError, Decoded};

/// One row of the decode table: the meaning of one server id.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Row {
    /// The server id.
    pub id: ServerId,
    /// The client template's value format (what fills its `%s`, catalogue §5): 0 nothing, 1 the first value, 2 both,
    /// 3 a monster from the second, 4 a card from the second, 5 a race from the first, 6 a skill from the second,
    /// 7 cards from the first (and second), 8 a raid from the first.
    pub format: u8,
    /// What it does.
    pub meaning: Meaning,
    /// What the first value is.
    pub first: Field,
    /// What the second value is.
    pub second: Field,
    /// When it acts, per container.
    pub when: When,
    /// Whether the action's party comes from the slot's cast type (`true`) or is the row's own.
    pub party_by_cast: bool,
    /// When it counts.
    pub condition: Condition,
    /// How sources combine.
    pub stacking: Stacking,
    /// How sure the row is, with its evidence.
    pub status: Verification,
    /// A second effect of the same slot.
    pub also: Option<Also>,
}

/// The second effect of a slot that means two things.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Also {
    /// What it does.
    pub meaning: Meaning,
    /// What the first value is for it.
    pub first: Field,
    /// What the second value is for it.
    pub second: Field,
    /// When it counts.
    pub condition: Condition,
}

/// What a row means; its numbers come from the fields.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Meaning {
    /// A stat: the amount field is its value.
    Stat(StatId, Op),
    /// A damage bucket: the amount field is its value.
    Damage(Bucket, Op),
    /// A proc: the chance field is its chance (100 without one).
    Proc(Action),
    /// A state.
    State(StateFlag),
    /// A mechanic with its own code.
    Special(SpecialId),
    /// Nothing on the server.
    Inert(Inert),
}

impl Meaning {
    /// The kind's stable name: `stat`, `damage`, `proc`, `state`, `special`, `inert`.
    #[must_use]
    pub const fn kind_name(self) -> &'static str {
        match self {
            Self::Stat(..) => "stat",
            Self::Damage(..) => "damage",
            Self::Proc(_) => "proc",
            Self::State(_) => "state",
            Self::Special(_) => "special",
            Self::Inert(_) => "inert",
        }
    }
}

/// What a stored value is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    /// Not read.
    None,
    /// The amount.
    Amount,
    /// The amount, as a decrease (the row's meaning lowers it).
    Less,
    /// A chance in percent.
    Chance,
    /// A buff card id.
    Card,
    /// A skill id.
    Skill,
    /// A monster id.
    Monster,
    /// A race code.
    Race,
    /// A raid index.
    Raid,
    /// Up to this card level.
    Level,
    /// A percent threshold.
    Threshold,
    /// An upper bound.
    Limit,
    /// The most stacks or times.
    Stacks,
    /// How many.
    Count,
    /// Cells.
    Cells,
    /// Seconds.
    Seconds,
    /// A group or category.
    Group,
    /// A number the mechanic's own code reads.
    Param,
    /// A number no source explains.
    Unknown,
}

impl Field {
    /// The stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::None => "-",
            Self::Amount => "amount",
            Self::Less => "-amount",
            Self::Chance => "chance",
            Self::Card => "card",
            Self::Skill => "skill",
            Self::Monster => "monster",
            Self::Race => "race",
            Self::Raid => "raid",
            Self::Level => "level",
            Self::Threshold => "threshold",
            Self::Limit => "limit",
            Self::Stacks => "stacks",
            Self::Count => "count",
            Self::Cells => "cells",
            Self::Seconds => "seconds",
            Self::Group => "group",
            Self::Param => "param",
            Self::Unknown => "unknown",
        }
    }

    /// Whether the field names a definition or a code (never added across sources, R4).
    #[must_use]
    pub const fn is_id(self) -> bool {
        matches!(self, Self::Card | Self::Skill | Self::Monster | Self::Race | Self::Raid)
    }
}

/// When a row acts, by container.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum When {
    /// While held: passive on a worn item, a running buff, a tattoo or a rune; for the cast on a skill; on use for a
    /// consumable; on a monster, by its slot.
    Held,
    /// As the container says: on a worn item or tattoo by the slot's cast type and side; on use for a consumable; on
    /// a buff card at its start, or every interval when the slot has one; for the cast on a skill; on a monster, by
    /// its slot.
    ByContainer,
    /// On this event, whatever the container (the sub-type names its trigger).
    Trigger(TriggerEvent),
    /// An aura: every [`AURA_MS`] while held (a worn item, a running buff, a tattoo, a rune), whatever interval the
    /// slot stores; in any other container as [`When::Held`].
    Aura,
}

/// The cadence of the area auras (104.2 damage, 104.5 cards): 1.5 s. Source: their client texts ("every 1.5
/// seconds") and the reference server's card loader, which gives these four ids a tick period of 1.5 s whatever the
/// stored interval (card 1482 stores none).
pub const AURA_MS: u16 = 1_500;

impl When {
    /// The stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Held => "held",
            Self::ByContainer => "by container",
            Self::Trigger(event) => event.name(),
            Self::Aura => "every 1.5 s",
        }
    }
}

impl Row {
    /// Decodes a raw slot with this row.
    ///
    /// # Errors
    ///
    /// [`DecodeError::BadReference`] when a value typed as an id is not one.
    pub fn decode(&self, raw: RawBCard, container: Container) -> Result<Decoded, DecodeError> {
        let first = self.arg(self.first, raw.first, raw.first_scale, 1)?;
        let second = self.arg(self.second, raw.second, raw.second_scale, 2)?;
        let args = Args { first, second };
        let when = self.activation(container);
        let party = self.party_by_cast.then(|| receiver(container)).flatten();
        let effect = |meaning: Meaning, args: Args, condition: Condition| Effect {
            what: kind(meaning, args, party),
            when,
            condition,
            stacking: self.stacking,
            status: self.status,
            args,
            origin: Origin::BCard(raw),
        };
        let main = effect(self.meaning, args, self.condition);
        Ok(match self.also {
            None => Decoded::one(main),
            Some(also) => {
                let first = self.arg(also.first, raw.first, raw.first_scale, 1)?;
                let second = self.arg(also.second, raw.second, raw.second_scale, 2)?;
                Decoded::two(main, effect(also.meaning, Args { first, second }, also.condition))
            }
        })
    }

    /// The activation of this row in a container.
    #[must_use]
    pub const fn activation(&self, container: Container) -> Activation {
        match self.when {
            When::Trigger(event) => Activation::Trigger(event),
            When::Aura => match container {
                Container::Worn { .. } | Container::Card { .. } | Container::Tattoo { .. } | Container::Rune => {
                    Activation::Every { ms: AURA_MS }
                }
                _ => Self::held(container),
            },
            When::Held => Self::held(container),
            When::ByContainer => match container {
                Container::Worn { cast, side } => worn(cast, side),
                Container::Tattoo { cast } => worn(cast, WornSide::Passive),
                Container::Consumable => Activation::OnApply,
                Container::Card { interval: 0, .. } => Activation::OnApply,
                Container::Card { interval, .. } => Activation::Periodic { every: interval },
                Container::Skill { cast } | Container::SkillUpgrade { cast } => Activation::Cast(cast_target(cast)),
                Container::MonsterBasic { slot, .. } => monster_basic(slot),
                Container::MonsterCard { slot, .. } => monster_card(slot),
                Container::MonsterMode { .. } => Activation::Trigger(TriggerEvent::ModeStart),
                Container::Rune => Activation::Passive,
            },
        }
    }

    /// The activation of a row held in a container.
    const fn held(container: Container) -> Activation {
        match container {
            Container::Worn { .. } | Container::Card { .. } | Container::Tattoo { .. } | Container::Rune => {
                Activation::Passive
            }
            Container::Consumable => Activation::OnApply,
            Container::Skill { cast } | Container::SkillUpgrade { cast } => Activation::Cast(cast_target(cast)),
            Container::MonsterBasic { slot, .. } => monster_basic(slot),
            Container::MonsterCard { slot, .. } => monster_card(slot),
            Container::MonsterMode { .. } => Activation::Trigger(TriggerEvent::ModeStart),
        }
    }

    fn arg(&self, field: Field, stored: i32, scale: Scale, position: u8) -> Result<Arg, DecodeError> {
        // The stored sign only selects the server id; the value is its magnitude (catalogue §0).
        let magnitude = i32::try_from(stored.unsigned_abs()).unwrap_or(i32::MAX);
        let value = Value::new(magnitude, scale);
        let bad = DecodeError::BadReference {
            id: self.id,
            position,
            value: stored,
        };
        let id = |max: u32| -> Result<u32, DecodeError> {
            let number = magnitude.unsigned_abs();
            if matches!(scale, Scale::Flat) && number <= max {
                Ok(number)
            } else {
                Err(bad)
            }
        };
        Ok(match field {
            Field::None => Arg::None,
            Field::Amount => Arg::Amount(value),
            Field::Less => Arg::Amount(value.negated()),
            Field::Chance => Arg::Chance(value),
            Field::Card => Arg::Card(CardId::new(narrow(id(u16::MAX.into())?))),
            Field::Skill => Arg::Skill(SkillVnum::new(narrow(id(u16::MAX.into())?))),
            Field::Monster => Arg::Monster(MonsterVnum::new(id(u32::MAX)?)),
            Field::Race => Arg::Race(narrow(id(u16::MAX.into())?)),
            Field::Raid => Arg::Raid(narrow(id(u16::MAX.into())?)),
            Field::Level => Arg::Level(value),
            Field::Threshold => Arg::Threshold(value),
            Field::Limit => Arg::Limit(value),
            Field::Stacks => Arg::Stacks(value),
            Field::Count => Arg::Count(value),
            Field::Cells => Arg::Cells(value),
            Field::Seconds => Arg::Seconds(value),
            Field::Group => Arg::Group(value),
            Field::Param => Arg::Param(value),
            Field::Unknown => Arg::Unknown(value),
        })
    }
}

/// A number already checked to fit `u16`.
fn narrow(number: u32) -> u16 {
    u16::try_from(number).unwrap_or(u16::MAX)
}

fn kind(meaning: Meaning, args: Args, party: Option<Party>) -> EffectKind {
    let amount = args.amount().unwrap_or(Value::Flat(0));
    match meaning {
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
        Meaning::Proc(action) => {
            let chance = args
                .both()
                .into_iter()
                .find_map(|arg| match arg {
                    Arg::Chance(chance) => Some(chance),
                    _ => None,
                })
                .unwrap_or(Value::Flat(100));
            let action = match party {
                Some(party) => action.with_party(party),
                None => action,
            };
            EffectKind::Proc { chance, action }
        }
        Meaning::State(flag) => EffectKind::State(flag),
        Meaning::Special(special) => EffectKind::Special(special),
        Meaning::Inert(why) => EffectKind::Inert(why),
    }
}

/// Who a slot's cast type sends an action to, if the container has a cast type that says.
///
/// Source: reference server, the trigger dispatch (cast 1 on the opponent of the hit, cast 2 on the holder) and the
/// cast type enum (3 every target around, 4 target and self).
const fn receiver(container: Container) -> Option<Party> {
    let cast = match container {
        Container::Worn { cast, .. }
        | Container::Skill { cast }
        | Container::SkillUpgrade { cast }
        | Container::Tattoo { cast }
        | Container::MonsterBasic { cast, .. }
        | Container::MonsterCard { cast, .. }
        | Container::MonsterMode { cast } => cast,
        Container::Consumable | Container::Card { .. } | Container::Rune => return None,
    };
    match cast {
        CastType::SelfCast | CastType::Defence => Some(Party::Holder),
        CastType::Attack => Some(Party::Opponent),
        CastType::AllTargets => Some(Party::Around),
        CastType::TargetAndSelf => Some(Party::OpponentAndHolder),
        CastType::Other(_) => None,
    }
}

const fn cast_target(cast: CastType) -> CastTarget {
    match cast {
        CastType::SelfCast => CastTarget::Caster,
        CastType::Attack => CastTarget::Target,
        CastType::Defence => CastTarget::Defence,
        CastType::AllTargets => CastTarget::AllAround,
        CastType::TargetAndSelf => CastTarget::TargetAndCaster,
        CastType::Other(_) => CastTarget::Unknown,
    }
}

/// A worn item's or tattoo's triggered slot.
///
/// Source: reference server, the trigger dispatch: cast 0 is a passive part of the item; casts 1 and 2 run on hits,
/// on attack for weapons, specialist card and weapon skin, on defence for armour, costume suit, wings and hat. For
/// any other slot the cast type picks the side (assumed: the reference server runs no hit triggers there).
const fn worn(cast: CastType, side: WornSide) -> Activation {
    match (cast, side) {
        (CastType::SelfCast, _) => Activation::Passive,
        (_, WornSide::Attack) => Activation::Trigger(TriggerEvent::Attack),
        (_, WornSide::Defence) => Activation::Trigger(TriggerEvent::Defend),
        (CastType::Attack, WornSide::Passive) => Activation::Trigger(TriggerEvent::Attack),
        (CastType::Defence, WornSide::Passive) => Activation::Trigger(TriggerEvent::Defend),
        (_, WornSide::Passive) => Activation::Passive,
    }
}

/// Source: catalogue §0: odd `basic_effects` slots when the monster attacks, even slots when it is attacked.
const fn monster_basic(slot: u8) -> Activation {
    if slot % 2 == 1 {
        Activation::Trigger(TriggerEvent::Attack)
    } else {
        Activation::Trigger(TriggerEvent::Defend)
    }
}

/// Source: catalogue §0: `card_effects` slot 1 on the first attack, the others when the monster dies.
const fn monster_card(slot: u8) -> Activation {
    if slot <= 1 {
        Activation::Trigger(TriggerEvent::FirstAttack)
    } else {
        Activation::Trigger(TriggerEvent::Death)
    }
}

impl Action {
    /// The same action landing on `party`, for actions that land on someone.
    #[must_use]
    pub const fn with_party(self, party: Party) -> Self {
        match self {
            Self::ApplyCard(_) => Self::ApplyCard(party),
            Self::RemoveCard(_) => Self::RemoveCard(party),
            Self::Cleanse(which, _) => Self::Cleanse(which, party),
            Self::Restore(pool, basis, _) => Self::Restore(pool, basis, party),
            Self::Damage(basis, _) => Self::Damage(basis, party),
            Self::ResetCooldown(_) => Self::ResetCooldown(party),
            other => other,
        }
    }
}
