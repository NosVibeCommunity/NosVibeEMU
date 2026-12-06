//! The effect model: one typed `Effect` for everything that changes combat or stats (plan §8.1).
//!
//! Combat code never sees raw `(type, sub-type, first, second)` numbers: it reads what an effect is
//! ([`EffectKind`]), when it acts ([`Activation`]), when it counts ([`Condition`]), how sources combine
//! ([`Stacking`]), how sure the rule is ([`Verification`]) and its typed numbers ([`Args`]). [`Origin`] keeps the raw
//! slot for texts and traces only.

use core::fmt;

use ids::{CardId, MonsterVnum, SkillVnum};

use crate::action::{Action, SpecialId, TriggerEvent};
use crate::bucket::Bucket;
use crate::condition::Condition;
use crate::options::{CellonOption, ShellOption};
use crate::raw::RawBCard;
use crate::stat_id::StatId;
use crate::state::StateFlag;
use crate::value::Value;

/// A decoded effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Effect {
    /// What it does.
    pub what: EffectKind,
    /// When it acts.
    pub when: Activation,
    /// When it counts. Anything but [`Condition::None`] keeps it out of the sheet's totals.
    pub condition: Condition,
    /// How values of several sources combine.
    pub stacking: Stacking,
    /// How sure the decode rule is.
    pub status: Verification,
    /// Its numbers, typed.
    pub args: Args,
    /// Where it came from: the raw slot, for the client's text and the trace.
    pub origin: Origin,
}

/// What an effect does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EffectKind {
    /// A plain stat on the sheet.
    Stat {
        /// The stat.
        stat: StatId,
        /// How the value applies.
        op: Op,
        /// The value (negative lowers the stat).
        value: Value,
    },
    /// A modifier inside the damage pipeline.
    Damage {
        /// The bucket.
        bucket: Bucket,
        /// How the value applies.
        op: Op,
        /// The value.
        value: Value,
    },
    /// A chance to do something.
    Proc {
        /// The chance in percent (100 when the row has none).
        chance: Value,
        /// What it does; its numbers are the args.
        action: Action,
    },
    /// A state while the effect lasts.
    State(StateFlag),
    /// A mechanic with its own code; its numbers are the args.
    Special(SpecialId),
    /// Nothing happens on the server.
    Inert(Inert),
}

/// How a value applies to its stat or bucket.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Op {
    /// Added (R2).
    Add,
    /// Multiplies (×N; a negative value divides, the convention is open, catalogue §6.1).
    Multiply,
    /// Replaces the normal value.
    Set,
    /// An upper bound.
    Cap,
}

impl Op {
    /// The stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Add => "add",
            Self::Multiply => "multiply",
            Self::Set => "set",
            Self::Cap => "cap",
        }
    }
}

/// Why an effect does nothing on the server.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Inert {
    /// A marker: a text whose effect is another row's (scroll markers, "cast Drain" next to the drain).
    Marker,
    /// Only the client acts on it (a visual).
    ClientOnly,
    /// The client's table has the sub-type but no text and no use.
    Empty,
    /// No source says what it does: counted as unknown in the coverage report.
    Unknown,
}

impl Inert {
    /// The stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Marker => "marker",
            Self::ClientOnly => "client_only",
            Self::Empty => "empty",
            Self::Unknown => "unknown",
        }
    }
}

/// When an effect acts.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Activation {
    /// While held: a worn item, a running buff, a tattoo, a rune.
    Passive,
    /// For one cast of the skill that carries it, on the targets of its cast type.
    Cast(CastTarget),
    /// Once, when it starts: a buff's start, a consumable's use.
    OnApply,
    /// Every interval while the buff runs; `every` is the card slot's interval as stored.
    Periodic {
        /// The stored interval.
        every: u16,
    },
    /// Every `ms` milliseconds while held, whatever interval the slot stores: an aura with its own cadence.
    Every {
        /// The cadence in milliseconds.
        ms: u16,
    },
    /// When an event fires.
    Trigger(TriggerEvent),
}

/// Who a skill's effect lands on, by the slot's cast type.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum CastTarget {
    /// The caster.
    Caster,
    /// The target.
    Target,
    /// The caster when it is hit (defence).
    Defence,
    /// Every target around the caster.
    AllAround,
    /// The target and the caster.
    TargetAndCaster,
    /// A cast type no source explains.
    Unknown,
}

/// How values of the same stat from several sources combine (catalogue §2.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Stacking {
    /// R2: sources add.
    Sum,
    /// The highest source counts.
    Max,
    /// R3, R4, R6: each source keeps its own entry (rolled per source; ids, thresholds and counters never add).
    UniquePerSource,
    /// R1: within a card group, the highest level wins.
    HighestLevelWins,
    /// The last source replaces the value.
    Override,
}

impl Stacking {
    /// The stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Sum => "sum",
            Self::Max => "max",
            Self::UniquePerSource => "unique_per_source",
            Self::HighestLevelWins => "highest_level_wins",
            Self::Override => "override",
        }
    }
}

/// How sure a decode rule is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Verification {
    /// Backed by evidence.
    Verified(Evidence),
    /// Read from the client's text and the data, not checked.
    Assumed,
    /// No source says what it does.
    Unknown,
}

impl Verification {
    /// The stable name: `verified (reference)`, `verified (calculator)`, `assumed`, `unknown`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Verified(Evidence::ReferenceServer) => "verified (reference)",
            Self::Verified(Evidence::Owner) => "verified (owner)",
            Self::Verified(Evidence::Game(_)) => "verified (game)",
            Self::Verified(Evidence::Calculator) => "verified (calculator)",
            Self::Assumed => "assumed",
            Self::Unknown => "unknown",
        }
    }
}

impl fmt::Display for Verification {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.name())
    }
}

/// The evidence behind a verified rule.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Evidence {
    /// The reference server's behaviour, found right by its audit (or fixed after it).
    ReferenceServer,
    /// A decision of the owner (2026-12-04: the damage research's decisions).
    Owner,
    /// An observation in the game, filed under `evidence/` (the path).
    Game(&'static str),
    /// The community damage calculator's answers, filed under `evidence/combat/` (phase 5 D92, D94); ranked below
    /// the game (plan §4).
    Calculator,
}

/// The typed numbers of an effect: what its first and second values mean, per its decode row.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Args {
    /// The first value.
    pub first: Arg,
    /// The second value.
    pub second: Arg,
}

impl Args {
    /// No numbers.
    pub const NONE: Self = Self {
        first: Arg::None,
        second: Arg::None,
    };

    /// Both values, first then second.
    #[must_use]
    pub const fn both(self) -> [Arg; 2] {
        [self.first, self.second]
    }

    /// The effect's amount, if it has one.
    #[must_use]
    pub fn amount(self) -> Option<Value> {
        self.both().into_iter().find_map(|arg| match arg {
            Arg::Amount(value) => Some(value),
            _ => None,
        })
    }

    /// The card it names, if any.
    #[must_use]
    pub fn card(self) -> Option<CardId> {
        self.both().into_iter().find_map(|arg| match arg {
            Arg::Card(card) => Some(card),
            _ => None,
        })
    }

    /// The skill it names, if any.
    #[must_use]
    pub fn skill(self) -> Option<SkillVnum> {
        self.both().into_iter().find_map(|arg| match arg {
            Arg::Skill(skill) => Some(skill),
            _ => None,
        })
    }

    /// The monster it names, if any.
    #[must_use]
    pub fn monster(self) -> Option<MonsterVnum> {
        self.both().into_iter().find_map(|arg| match arg {
            Arg::Monster(monster) => Some(monster),
            _ => None,
        })
    }
}

/// One typed value of an effect.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Arg {
    /// Not read.
    None,
    /// The effect's size, signed by its meaning.
    Amount(Value),
    /// A chance in percent.
    Chance(Value),
    /// A buff card.
    Card(CardId),
    /// A skill.
    Skill(SkillVnum),
    /// A monster or NPC.
    Monster(MonsterVnum),
    /// A race code: race × 10 + sub-race (catalogue §4.6).
    Race(u16),
    /// A raid's index (value format 8).
    Raid(u16),
    /// Up to this card level.
    Level(Value),
    /// A percent threshold (HP, a bar).
    Threshold(Value),
    /// An upper bound of the amount (per hit, in total).
    Limit(Value),
    /// The most stacks or times.
    Stacks(Value),
    /// How many (summons, uses, hits, tokens).
    Count(Value),
    /// A distance in cells.
    Cells(Value),
    /// A duration in seconds.
    Seconds(Value),
    /// A card group, monster group or category.
    Group(Value),
    /// A number only the mechanic's own code reads.
    Param(Value),
    /// A number no source explains.
    Unknown(Value),
}

/// Where an effect came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Origin {
    /// A BCard slot.
    BCard(RawBCard),
    /// A shell line.
    Shell {
        /// The option.
        option: ShellOption,
        /// The line's value.
        value: i32,
    },
    /// A cellon line.
    Cellon {
        /// The option.
        option: CellonOption,
        /// The line's value.
        value: i32,
    },
}
