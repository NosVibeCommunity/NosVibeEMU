//! The procs of a hit (plan §8.4; `damage.md` §2.2): collected from each side's layers by [`TriggerEvent`] and from
//! the skill's per-target effects, filtered by condition, each rolled on its own (R3), once per hit (a proc never
//! re-triggers within the hit). A proc that modifies the hit joins the sums ([`FiredModifiers`]); every other action
//! goes to the outcome for the combat and buff systems.

use effects::{Action, Activation, CastTarget, EffectKind, TriggerEvent};

use super::conditions::holds;
use super::context::HitContext;
use super::modifiers::{FiredModifier, FiredModifiers};
use super::outcome::{Actions, Fired, Side, SourceRef};
use super::rolls::{Chance, Rolls};
use super::trace::{RollKind, RollRecord, Sink};
use crate::stats::Target;

/// Where the procs of a hit go.
pub(super) struct Collected<'o> {
    /// Hit modifiers.
    pub modifiers: &'o mut FiredModifiers,
    /// Other actions.
    pub actions: &'o mut Actions,
}

/// One proc: rolled, traced, and sorted.
fn fire(
    source: SourceRef,
    side: Side,
    effect: &effects::Effect,
    (chance, amount): (i32, i32),
    rolls: &mut dyn Rolls,
    t: &mut Sink<'_>,
    into: &mut Collected<'_>,
) {
    let chance = Chance::pct(chance);
    let fired = rolls.proc(source, chance);
    t.roll(&RollRecord {
        kind: RollKind::Proc,
        source: Some(source),
        low: i64::from(chance.get()),
        high: i64::from(Chance::SCALE),
        value: i64::from(fired),
    });
    if !fired {
        return;
    }
    let target = match effect.what {
        EffectKind::Proc {
            action: Action::ModifyHit(bucket),
            ..
        }
        | EffectKind::Damage { bucket, .. } => Some(Target::Bucket(bucket)),
        EffectKind::Stat { stat, .. } => Some(Target::Stat(stat)),
        _ => None,
    };
    match (target, effect.what) {
        (Some(target), _) => into.modifiers.push(FiredModifier {
            side,
            target,
            value: amount,
            source,
            status: effect.status,
        }),
        (None, EffectKind::Proc { action, .. }) => into.actions.push(Fired {
            source,
            action,
            effect: *effect,
            amount,
        }),
        // States and specials that wait for an event are carried out by their systems, not by a hit.
        (None, _) => {}
    }
}

/// Rolls the procs of `side`'s layers that wait for one of `events`.
pub(super) fn roll_side(
    ctx: &HitContext<'_>,
    side: Side,
    events: &[TriggerEvent],
    rolls: &mut dyn Rolls,
    t: &mut Sink<'_>,
    into: &mut Collected<'_>,
) {
    let fighter = match side {
        Side::Target => &ctx.target,
        Side::Attacker | Side::Skill => &ctx.attacker,
    };
    // The attacker's other weapon's shell procs are not this hit's (Phase 4: each weapon's shell for that weapon only).
    let other = match side {
        Side::Target => None,
        Side::Attacker | Side::Skill => fighter.weapon.map(|weapon| 1 - weapon.min(1)),
    };
    for (layer_index, layer) in fighter.layers() {
        for entry in layer.procs() {
            let Activation::Trigger(event) = entry.effect.when else {
                continue;
            };
            if other.is_some() && layer.contribution_weapon(entry.contribution) == other {
                continue;
            }
            if !events.contains(&event) || !holds(&entry.effect, side, ctx) {
                continue;
            }
            let source = SourceRef {
                side,
                layer: layer_index,
                index: entry.contribution,
            };
            fire(
                source,
                side,
                &entry.effect,
                (entry.chance, entry.amount),
                rolls,
                t,
                into,
            );
        }
    }
}

/// Rolls the skill's per-target procs (cast on the target, around, or both).
pub(super) fn roll_skill(ctx: &HitContext<'_>, rolls: &mut dyn Rolls, t: &mut Sink<'_>, into: &mut Collected<'_>) {
    let level = u16::from(ctx.attacker.level);
    for (index, effect) in (0u16..).zip(ctx.skill.effects) {
        let per_target = matches!(
            effect.when,
            Activation::Cast(CastTarget::Target | CastTarget::AllAround | CastTarget::TargetAndCaster)
        );
        let EffectKind::Proc { chance, .. } = effect.what else {
            continue;
        };
        if !per_target || !holds(effect, Side::Skill, ctx) {
            continue;
        }
        let amount = effect.args.amount().map_or(0, |value| value.resolve(level));
        let source = SourceRef {
            side: Side::Skill,
            layer: 0,
            index,
        };
        // The skill's modifiers join the attacker's sums.
        fire(
            source,
            Side::Attacker,
            effect,
            (chance.resolve(level), amount),
            rolls,
            t,
            into,
        );
    }
}
