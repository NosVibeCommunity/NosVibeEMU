//! [`Trace`]: a sink that receives every stage's inputs and output, every modifier with its source and every roll
//! of a hit (D93). [`Off`] records nothing: the pipeline asks [`Trace::enabled`] once and calls nothing else, so a
//! hit with tracing off costs nothing and allocates nothing. [`Recorded`] keeps everything (it allocates: only when
//! tracing).

use effects::Verification;

use super::outcome::SourceRef;
use crate::stats::Target;

/// A step of the pipeline, in pipeline order (`docs/spec/combat/damage.md` §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Step {
    /// Hit or miss.
    Hit,
    /// The crit roll.
    Crit,
    /// The procs rolled for the hit.
    Procs,
    /// The upgrade lead and its bonus.
    Upgrade,
    /// The crit midpoint of the weapon range.
    CritMidpoint,
    /// The damage roll.
    Roll,
    /// The base attack `B0`: the roll and flat attack.
    BaseFlat,
    /// Shell S-% and race shells.
    ShellPct,
    /// The +15.
    Plus15,
    /// Soft damage.
    Soft,
    /// Attack % before defence (103.x).
    AttackPct,
    /// Attack factors (×N).
    BaseFactor,
    /// The target's defence `V`.
    Defence,
    /// `N = max(0, G − V)`.
    Physical,
    /// The crit multiplier.
    CritDamage,
    /// The hidden defence of a monster.
    HiddenDefence,
    /// Morale.
    Morale,
    /// Type B: damage taken by attack kind, range, boss reductions.
    TypeB,
    /// Element damage.
    Element,
    /// The sum.
    Sum,
    /// Type A: one multiplier per kind.
    TypeA,
    /// PvP: the halving.
    Pvp,
    /// The low-damage rule.
    LowDamage,
    /// A monster's level bonus on a player.
    MonsterBonus,
    /// Setters and caps.
    Setter,
}

impl Step {
    /// The stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hit => "hit",
            Self::Crit => "crit",
            Self::Procs => "procs",
            Self::Upgrade => "upgrade",
            Self::CritMidpoint => "crit_midpoint",
            Self::Roll => "roll",
            Self::BaseFlat => "base_flat",
            Self::ShellPct => "shell_pct",
            Self::Plus15 => "plus_15",
            Self::AttackPct => "attack_pct",
            Self::BaseFactor => "base_factor",
            Self::Soft => "soft",
            Self::Defence => "defence",
            Self::Physical => "physical",
            Self::CritDamage => "crit_damage",
            Self::HiddenDefence => "hidden_defence",
            Self::Morale => "morale",
            Self::TypeB => "type_b",
            Self::Element => "element",
            Self::Sum => "sum",
            Self::TypeA => "type_a",
            Self::Pvp => "pvp",
            Self::LowDamage => "low_damage",
            Self::MonsterBonus => "monster_bonus",
            Self::Setter => "setter",
        }
    }
}

/// How a stage rounds its result.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Rounding {
    /// Integers only: nothing to round.
    Exact,
    /// Down (toward negative infinity).
    Floor,
    /// Up.
    Ceil,
}

impl Rounding {
    /// The stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Exact => "exact",
            Self::Floor => "floor",
            Self::Ceil => "ceil",
        }
    }
}

/// A named number a stage read.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Input {
    /// Its name (`base`, `s_pct`, ...).
    pub name: &'static str,
    /// Its value.
    pub value: i64,
}

/// A stage's inputs and output.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct StageRecord<'a> {
    /// The stage.
    pub step: Step,
    /// What it read.
    pub inputs: &'a [Input],
    /// What it gave.
    pub output: i64,
    /// How it rounded.
    pub rounding: Rounding,
}

/// How a modifier entered the hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Via {
    /// Always on: part of its layer's total.
    Total,
    /// Conditional, and the hit meets its condition.
    Conditional,
    /// A proc that fired for this hit.
    Proc,
    /// Apart from the totals: a factor, setter or cap.
    Apart,
    /// One of the skill's own effects.
    Skill,
    /// Already in the profile number the stage starts from (the attack's range, the defence, a rate): shown where it
    /// acts, not added again.
    Profile,
}

impl Via {
    /// The stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Total => "total",
            Self::Conditional => "conditional",
            Self::Proc => "proc",
            Self::Apart => "apart",
            Self::Skill => "skill",
            Self::Profile => "profile",
        }
    }
}

/// A modifier a stage applied.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ModifierRecord {
    /// The stage that read it.
    pub step: Step,
    /// Its source: the contribution gives its source and client text (plan §8.2).
    pub source: SourceRef,
    /// The stat or bucket.
    pub target: Target,
    /// Its value.
    pub value: i32,
    /// How it entered.
    pub via: Via,
    /// Its decode row's verification: the effect's, or for an always-on total the contribution's; `None` for our own
    /// numbers (a base value, an item's own number).
    pub status: Option<Verification>,
}

/// Which roll.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RollKind {
    /// Hit or miss.
    Hit,
    /// Crit or not.
    Crit,
    /// The damage roll.
    Range,
    /// A proc.
    Proc,
    /// The low-damage roll.
    LowDamage,
}

impl RollKind {
    /// The stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Hit => "hit",
            Self::Crit => "crit",
            Self::Range => "range",
            Self::Proc => "proc",
            Self::LowDamage => "low_damage",
        }
    }
}

/// A roll: its range (`low..=high`; a chance is `0..=10_000` with `low` the chance) and its value (1 or 0 for a
/// chance).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct RollRecord {
    /// Which roll.
    pub kind: RollKind,
    /// A proc's source.
    pub source: Option<SourceRef>,
    /// The chance in hundredths of a percent, or the least value of a range.
    pub low: i64,
    /// The most value of a range (10,000 for a chance).
    pub high: i64,
    /// What it gave (1 yes, 0 no for a chance).
    pub value: i64,
}

/// A sink for a hit's breakdown.
pub trait Trace {
    /// Whether it records anything. Asked once per hit: when `false`, nothing else is called.
    fn enabled(&self) -> bool;
    /// A stage's inputs and output.
    fn stage(&mut self, record: &StageRecord<'_>);
    /// A modifier a stage applied.
    fn modifier(&mut self, record: &ModifierRecord);
    /// A roll.
    fn roll(&mut self, record: &RollRecord);
}

/// No trace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Off;

impl Trace for Off {
    fn enabled(&self) -> bool {
        false
    }

    fn stage(&mut self, _record: &StageRecord<'_>) {}

    fn modifier(&mut self, _record: &ModifierRecord) {}

    fn roll(&mut self, _record: &RollRecord) {}
}

/// A stage, owned.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct RecordedStage {
    /// The stage.
    pub step: Step,
    /// What it read.
    pub inputs: Vec<Input>,
    /// What it gave.
    pub output: i64,
    /// How it rounded.
    pub rounding: Rounding,
}

/// One entry of a recorded trace.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Event {
    /// A stage.
    Stage(RecordedStage),
    /// A modifier.
    Modifier(ModifierRecord),
    /// A roll.
    Roll(RollRecord),
}

/// Every event of a hit, in order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Recorded {
    /// The events.
    pub events: Vec<Event>,
}

impl Recorded {
    /// An empty trace.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The stages, in order.
    pub fn stages(&self) -> impl Iterator<Item = &RecordedStage> {
        self.events.iter().filter_map(|event| match event {
            Event::Stage(stage) => Some(stage),
            _ => None,
        })
    }

    /// A stage's record, if it ran.
    #[must_use]
    pub fn stage(&self, step: Step) -> Option<&RecordedStage> {
        self.stages().find(|stage| stage.step == step)
    }

    /// The modifiers, in order.
    pub fn modifiers(&self) -> impl Iterator<Item = &ModifierRecord> {
        self.events.iter().filter_map(|event| match event {
            Event::Modifier(modifier) => Some(modifier),
            _ => None,
        })
    }

    /// The rolls, in order.
    pub fn rolls(&self) -> impl Iterator<Item = &RollRecord> {
        self.events.iter().filter_map(|event| match event {
            Event::Roll(roll) => Some(roll),
            _ => None,
        })
    }
}

impl Trace for Recorded {
    fn enabled(&self) -> bool {
        true
    }

    fn stage(&mut self, record: &StageRecord<'_>) {
        self.events.push(Event::Stage(RecordedStage {
            step: record.step,
            inputs: record.inputs.to_vec(),
            output: record.output,
            rounding: record.rounding,
        }));
    }

    fn modifier(&mut self, record: &ModifierRecord) {
        self.events.push(Event::Modifier(*record));
    }

    fn roll(&mut self, record: &RollRecord) {
        self.events.push(Event::Roll(*record));
    }
}

/// A trace with its answer to [`Trace::enabled`], asked once per hit: what the pipeline passes around.
pub(super) struct Sink<'t> {
    /// The trace.
    pub sink: &'t mut dyn Trace,
    /// Whether it records.
    pub on: bool,
}

impl Sink<'_> {
    /// Reports a modifier when recording.
    pub fn modifier(&mut self, record: &ModifierRecord) {
        if self.on {
            self.sink.modifier(record);
        }
    }

    /// Reports a roll when recording.
    pub fn roll(&mut self, record: &RollRecord) {
        if self.on {
            self.sink.roll(record);
        }
    }
}
