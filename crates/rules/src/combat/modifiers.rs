//! What a hit adds up of a side's modifiers (`damage.md` §3): a stat's or bucket's value is its layers' always-on
//! totals, its conditional entries that the hit meets, the procs that fired for this hit and, on the attacker's side,
//! the skill's own effects. Factors, setters and caps are read apart. Nothing allocates; with tracing on, each
//! modifier is reported with its source.

use effects::{Activation, Bucket, CastTarget, Effect, EffectKind, Op, StatId, Verification};

use super::conditions::{holds, scale};
use super::context::{HitContext, Layer};
use super::outcome::{Side, SourceRef};
use super::trace::{ModifierRecord, Sink, Step, Via};
use crate::stats::Target;

/// A modifier a proc gave for this hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct FiredModifier {
    /// Whose sum it joins.
    pub side: Side,
    /// The stat or bucket.
    pub target: Target,
    /// Its value.
    pub value: i32,
    /// Where it came from.
    pub source: SourceRef,
    /// Its decode row's verification.
    pub status: Verification,
}

/// The most modifiers procs give one hit; more are counted, not kept.
pub(super) const MAX_FIRED: usize = 32;

/// The modifiers procs gave this hit: a fixed list.
#[derive(Clone, Copy, Debug)]
pub(super) struct FiredModifiers {
    items: [Option<FiredModifier>; MAX_FIRED],
    len: usize,
    pub dropped: u8,
}

impl FiredModifiers {
    pub const fn new() -> Self {
        Self {
            items: [None; MAX_FIRED],
            len: 0,
            dropped: 0,
        }
    }

    pub fn push(&mut self, modifier: FiredModifier) {
        match self.items.get_mut(self.len) {
            Some(slot) => {
                *slot = Some(modifier);
                self.len += 1;
            }
            None => self.dropped = self.dropped.saturating_add(1),
        }
    }

    fn iter(&self) -> impl Iterator<Item = &FiredModifier> {
        self.items.iter().flatten()
    }
}

/// The value of a skill effect that adds to a stat or bucket for this hit (the attacker's level resolves it).
///
/// The skill's effects cast on the target, around, or both, its passive rows, and (`damage.md` question 10, settled)
/// those cast on the caster: a skill's own attack it gives its caster counts for that hit. Source: calculator
/// (`element/self_cast_skill_effects_count`: skill 262's 3.41 +200 magic attack and 7.11 +150 fire energy, both cast
/// 0, counted: 1213; `range/calculator.toml`: skill 240's 3.31 +20 ranged attack, cast 0, counted).
fn skill_value(effect: &Effect, target: Target, level: u16) -> Option<i32> {
    let counted = matches!(
        effect.when,
        Activation::Passive
            | Activation::Cast(
                CastTarget::Caster | CastTarget::Target | CastTarget::AllAround | CastTarget::TargetAndCaster
            )
    );
    if !counted {
        return None;
    }
    match effect.what {
        EffectKind::Stat {
            stat,
            op: Op::Add,
            value,
        } if target == Target::Stat(stat) => Some(value.resolve(level)),
        EffectKind::Damage {
            bucket,
            op: Op::Add,
            value,
        } if target == Target::Bucket(bucket) => Some(value.resolve(level)),
        _ => None,
    }
}

/// A side's modifiers for one hit.
pub(super) struct Sums<'h, 'a> {
    pub ctx: &'h HitContext<'a>,
    pub fired: &'h FiredModifiers,
}

impl Sums<'_, '_> {
    /// The layers of a side.
    fn layers(&self, side: Side) -> [Option<&dyn Layer>; 2] {
        match side {
            Side::Target => self.ctx.target.layers,
            Side::Attacker | Side::Skill => self.ctx.attacker.layers,
        }
    }

    /// A stat's value: totals, conditional entries, procs, the skill.
    pub fn stat(&self, side: Side, stat: StatId, step: Step, t: &mut Sink<'_>) -> i32 {
        self.add_up(side, Target::Stat(stat), true, step, t)
    }

    /// A stat's value without its layers' totals: what joins a profile number that already holds them.
    pub fn stat_extra(&self, side: Side, stat: StatId, step: Step, t: &mut Sink<'_>) -> i32 {
        self.add_up(side, Target::Stat(stat), false, step, t)
    }

    /// A bucket's value: totals, conditional entries, procs, the skill.
    pub fn bucket(&self, side: Side, bucket: Bucket, step: Step, t: &mut Sink<'_>) -> i32 {
        self.add_up(side, Target::Bucket(bucket), true, step, t)
    }

    /// A bucket's value without its layers' totals.
    pub fn bucket_extra(&self, side: Side, bucket: Bucket, step: Step, t: &mut Sink<'_>) -> i32 {
        self.add_up(side, Target::Bucket(bucket), false, step, t)
    }

    /// The sum of a target's modifiers on a side.
    fn add_up(&self, side: Side, target: Target, totals: bool, step: Step, t: &mut Sink<'_>) -> i32 {
        let ctx = self.ctx;
        let mut sum: i64 = 0;
        let side = if side == Side::Skill { Side::Attacker } else { side };
        for (index, layer) in (0u8..).zip(self.layers(side)) {
            let Some(layer) = layer else { continue };
            if totals {
                let total = match target {
                    Target::Stat(stat) => layer.stat(stat),
                    Target::Bucket(bucket) => layer.bucket(bucket),
                    _ => 0,
                };
                sum += i64::from(total);
                if t.on && total != 0 {
                    trace_totals(layer, side, index, target, step, t);
                }
            }
            for entry in layer.conditional() {
                if entry.target != target || entry.op() != Op::Add || !holds(&entry.effect, side, ctx) {
                    continue;
                }
                let value = entry.value.saturating_mul(scale(&entry.effect, side, ctx));
                sum += i64::from(value);
                {
                    t.modifier(&ModifierRecord {
                        step,
                        source: SourceRef {
                            side,
                            layer: index,
                            index: entry.contribution,
                        },
                        target,
                        value,
                        via: Via::Conditional,
                        status: Some(entry.effect.status),
                    });
                }
            }
        }
        for fired in self.fired.iter() {
            if fired.side != side || fired.target != target {
                continue;
            }
            sum += i64::from(fired.value);
            {
                t.modifier(&ModifierRecord {
                    step,
                    source: fired.source,
                    target,
                    value: fired.value,
                    via: Via::Proc,
                    status: Some(fired.status),
                });
            }
        }
        if side == Side::Attacker {
            let level = u16::from(ctx.attacker.level);
            for (index, effect) in (0u16..).zip(ctx.skill.effects) {
                let Some(value) = skill_value(effect, target, level) else {
                    continue;
                };
                if !holds(effect, Side::Skill, ctx) {
                    continue;
                }
                let value = value.saturating_mul(scale(effect, Side::Skill, ctx));
                sum += i64::from(value);
                {
                    t.modifier(&ModifierRecord {
                        step,
                        source: SourceRef {
                            side: Side::Skill,
                            layer: 0,
                            index,
                        },
                        target,
                        value,
                        via: Via::Skill,
                        status: Some(effect.status),
                    });
                }
            }
        }
        super::stages::saturate(sum)
    }

    /// Calls `each` with every always-on or met entry of a target with an operation other than adding (a factor, a
    /// setter, a cap), in layer order, and traces it.
    pub fn apart(&self, side: Side, target: Target, op: Op, step: Step, t: &mut Sink<'_>, mut each: impl FnMut(i32)) {
        let ctx = self.ctx;
        for (index, layer) in (0u8..).zip(self.layers(side)) {
            let Some(layer) = layer else { continue };
            let lists = [(layer.apart(), Via::Apart), (layer.conditional(), Via::Conditional)];
            for (list, via) in lists {
                for entry in list {
                    if entry.target != target || entry.op() != op || !holds(&entry.effect, side, ctx) {
                        continue;
                    }
                    each(entry.value);
                    {
                        t.modifier(&ModifierRecord {
                            step,
                            source: SourceRef {
                                side,
                                layer: index,
                                index: entry.contribution,
                            },
                            target,
                            value: entry.value,
                            via,
                            status: Some(entry.effect.status),
                        });
                    }
                }
            }
        }
    }
}

/// Traces the contributions that make a layer's always-on total of a target: those with no condition that are
/// neither a proc nor apart.
fn trace_totals(layer: &dyn Layer, side: Side, index: u8, target: Target, step: Step, t: &mut Sink<'_>) {
    for (at, contribution) in (0u16..).zip(layer.contributions()) {
        if contribution.target != target || contribution.condition != effects::Condition::None {
            continue;
        }
        let elsewhere = layer.procs().iter().any(|proc| proc.contribution == at)
            || layer.apart().iter().any(|entry| entry.contribution == at);
        if elsewhere {
            continue;
        }
        t.modifier(&ModifierRecord {
            step,
            source: SourceRef {
                side,
                layer: index,
                index: at,
            },
            target,
            value: contribution.value,
            via: Via::Total,
            status: None,
        });
    }
}
