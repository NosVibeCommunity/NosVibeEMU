//! What a hit adds up of a side's modifiers (`damage.md` §3): a stat's or bucket's value is its layers' always-on
//! totals, its conditional entries that the hit meets, the procs that fired for this hit and, on the attacker's side,
//! the skill's own effects. Factors, setters and caps are read apart. Nothing allocates; with tracing on, each
//! modifier is reported with its source.

use effects::{Activation, Bucket, CastTarget, Effect, EffectKind, Op, StatId, Verification};

use super::conditions::{holds, scale};
use super::context::{HitContext, Layer};
use super::outcome::{Side, SourceRef};
use super::trace::{ModifierRecord, Sink, Step, Via};
use crate::stats::{Entry, Target};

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
        self.items.get(..self.len).unwrap_or(&[]).iter().flatten()
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// Empty fired modifiers shared by step 0 (before procs roll).
pub(super) static EMPTY_FIRED: FiredModifiers = FiredModifiers::new();

/// Whether a skill effect can ever contribute to an additive stat or bucket modifier.
fn is_skill_modifier(effect: &Effect) -> bool {
    let counted = matches!(
        effect.when,
        Activation::Passive
            | Activation::Cast(
                CastTarget::Caster | CastTarget::Target | CastTarget::AllAround | CastTarget::TargetAndCaster
            )
    );
    counted
        && matches!(
            effect.what,
            EffectKind::Stat { op: Op::Add, .. } | EffectKind::Damage { op: Op::Add, .. }
        )
}

/// Cached direct references for one [`Layer`], gathered once per hit to avoid repeated virtual dispatch.
#[derive(Clone, Copy)]
struct LayerCache<'a> {
    layer: &'a dyn Layer,
    stats: Option<&'a [i32; StatId::COUNT]>,
    buckets: Option<&'a [i32; Bucket::COUNT]>,
    conditional: &'a [Entry],
    apart: &'a [Entry],
    /// Whether the excluded weapon (`other`) has shell entries on this layer.
    excludes_other: bool,
}

impl<'a> LayerCache<'a> {
    fn of(layer: &'a dyn Layer, other: Option<u8>) -> Self {
        let dense = layer.dense_totals();
        let excludes_other = other.is_some_and(|w| layer.weapon_shells_mask() & (1u8 << w.min(1)) != 0);
        Self {
            layer,
            stats: dense.map(|(s, _)| s),
            buckets: dense.map(|(_, b)| b),
            conditional: layer.conditional(),
            apart: layer.apart(),
            excludes_other,
        }
    }

    #[inline]
    fn total(&self, target: Target) -> i32 {
        match target {
            Target::Stat(stat) => match self.stats {
                Some(stats) => stats.get(stat.index()).copied().unwrap_or(0),
                None => self.layer.stat(stat),
            },
            Target::Bucket(bucket) => match self.buckets {
                Some(buckets) => buckets.get(bucket.index()).copied().unwrap_or(0),
                None => self.layer.bucket(bucket),
            },
            _ => 0,
        }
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
    ctx: &'h HitContext<'a>,
    fired: &'h FiredModifiers,
    attacker: [Option<LayerCache<'a>>; 2],
    target: [Option<LayerCache<'a>>; 2],
    has_skill_modifiers: bool,
}

impl<'h, 'a> Sums<'h, 'a> {
    pub fn new(ctx: &'h HitContext<'a>, fired: &'h FiredModifiers) -> Self {
        let other = ctx.attacker.weapon.map(|weapon| 1 - weapon.min(1));
        Self {
            ctx,
            fired,
            attacker: ctx.attacker.layers.map(|layer| layer.map(|l| LayerCache::of(l, other))),
            target: ctx.target.layers.map(|layer| layer.map(|l| LayerCache::of(l, None))),
            has_skill_modifiers: ctx.skill.effects.iter().any(is_skill_modifier),
        }
    }

    pub fn with_fired<'f>(&self, fired: &'f FiredModifiers) -> Sums<'f, 'a>
    where
        'h: 'f,
    {
        Sums {
            ctx: self.ctx,
            fired,
            attacker: self.attacker,
            target: self.target,
            has_skill_modifiers: self.has_skill_modifiers,
        }
    }

    /// The cached layers of a side.
    fn layers(&self, side: Side) -> [Option<LayerCache<'a>>; 2] {
        match side {
            Side::Target => self.target,
            Side::Attacker | Side::Skill => self.attacker,
        }
    }

    /// The weapon whose shell a side's attack leaves out: the attacker's other weapon (Phase 4: each weapon's shell
    /// counts for that weapon only); none on the target's side.
    fn other_weapon(&self, side: Side) -> Option<u8> {
        match side {
            Side::Target => None,
            Side::Attacker | Side::Skill => self.ctx.attacker.weapon.map(|weapon| 1 - weapon.min(1)),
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
        let other = self.other_weapon(side);
        for (index, cached) in (0u8..).zip(self.layers(side)) {
            let Some(cached) = cached else { continue };
            if totals {
                let all = cached.total(target);
                let total = match other {
                    Some(other) if cached.excludes_other => {
                        all.saturating_sub(cached.layer.weapon_share(target, other))
                    }
                    _ => all,
                };
                sum += i64::from(total);
                if t.on && total != 0 {
                    trace_totals(cached.layer, side, index, target, other, step, t);
                }
            } else if t.on {
                trace_in_profile(cached.layer, side, index, target, step, t);
            }
            if !cached.conditional.is_empty() {
                for entry in cached.conditional {
                    if entry.target != target || entry.op() != Op::Add {
                        continue;
                    }
                    if cached.excludes_other && cached.layer.contribution_weapon(entry.contribution) == other {
                        continue;
                    }
                    if !holds(&entry.effect, side, ctx) {
                        continue;
                    }
                    let value = entry.value.saturating_mul(scale(&entry.effect, side, ctx));
                    sum += i64::from(value);
                    if t.on {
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
        }
        if !self.fired.is_empty() {
            for fired in self.fired.iter() {
                if fired.side != side || fired.target != target {
                    continue;
                }
                sum += i64::from(fired.value);
                if t.on {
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
        }
        if side == Side::Attacker && self.has_skill_modifiers {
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
                if t.on {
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
        let other = self.other_weapon(side);
        for (index, cached) in (0u8..).zip(self.layers(side)) {
            let Some(cached) = cached else { continue };
            let lists = [(cached.apart, Via::Apart), (cached.conditional, Via::Conditional)];
            for (list, via) in lists {
                for entry in list {
                    if entry.target != target || entry.op() != op {
                        continue;
                    }
                    if cached.excludes_other && cached.layer.contribution_weapon(entry.contribution) == other {
                        continue;
                    }
                    if !holds(&entry.effect, side, ctx) {
                        continue;
                    }
                    each(entry.value);
                    if t.on {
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

/// Traces, for a stage that reads a profile number already holding a layer's always-on total of `target` (the attack's
/// range, the defence, the hit and dodge rates, the element), the specialist card's always-on contributions to it
/// (its points' effects and their fixed bonuses: `Source::Specialist`), as [`Via::Profile`]: shown where they act,
/// not added again.
fn trace_in_profile(layer: &dyn Layer, side: Side, index: u8, target: Target, step: Step, t: &mut Sink<'_>) {
    for (at, contribution) in (0u16..).zip(layer.contributions()) {
        let specialist = matches!(contribution.source, crate::stats::Source::Specialist { .. });
        if !specialist
            || contribution.target != target
            || contribution.condition != effects::Condition::None
            || contribution.value == 0
        {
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
            via: Via::Profile,
            status: contribution.status,
        });
    }
}

/// Traces the contributions that make a layer's always-on total of a target: those with no condition that are
/// neither a proc nor apart, nor a shell line of the weapon the hit does not use (`other`).
fn trace_totals(
    layer: &dyn Layer,
    side: Side,
    index: u8,
    target: Target,
    other: Option<u8>,
    step: Step,
    t: &mut Sink<'_>,
) {
    for (at, contribution) in (0u16..).zip(layer.contributions()) {
        if contribution.target != target || contribution.condition != effects::Condition::None {
            continue;
        }
        if other.is_some() && layer.contribution_weapon(at) == other {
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
            status: contribution.status,
        });
    }
}
