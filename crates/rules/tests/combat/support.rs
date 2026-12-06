//! Fighters, skills and effects written in code: invented numbers, no content rows.

use content::{AttackKind, Element};
use effects::{
    Action, Activation, Arg, Args, Bucket, Condition, Effect, EffectKind, Op, Origin, ShellOption, Stacking,
    TriggerEvent, Value, Verification,
};
use rules::combat::{
    Attack, Constants, Defence, Fighter, FighterKind, Forced, HitContext, HitOutcome, Layer, Off, Race, Range,
    SkillUse, hit,
};
use rules::stats::{Entry, ProcEntry, StateSet, Target};

/// A player attacking with `weapon` at `upgrade` and its own attack `own`, at `level`; no defence.
pub fn player(level: u8, own: i32, weapon: Range, upgrade: u8) -> Fighter<'static> {
    Fighter {
        kind: FighterKind::Player,
        level,
        race: None,
        boss: false,
        element: Element::Neutral,
        element_rate: 0,
        attack: Attack {
            own: Range { min: own, max: own },
            weapon: Some(weapon),
            upgrade,
            hit: 0,
            crit_chance: 0,
            crit_damage: 0,
        },
        defence: Defence::default(),
        hp: 1000,
        hp_max: 1000,
        buffs: 0,
        debuffs: 0,
        states: StateSet::default(),
        layers: [None, None],
        weapon: None,
        bar: None,
    }
}

/// A monster of `level` with `defence` against every kind, a low-level plant.
pub fn monster(level: u8, defence: i32) -> Fighter<'static> {
    Fighter {
        kind: FighterKind::Monster,
        level,
        race: Some(Race { race: 0, sub: 0 }),
        boss: false,
        element: Element::Neutral,
        element_rate: 0,
        attack: Attack {
            own: Range { min: 100, max: 100 },
            weapon: None,
            upgrade: 0,
            hit: 0,
            crit_chance: 0,
            crit_damage: 0,
        },
        defence: Defence {
            total: [defence; 3],
            armour: [defence; 3],
            ..Defence::default()
        },
        hp: 10_000,
        hp_max: 10_000,
        buffs: 0,
        debuffs: 0,
        states: StateSet::default(),
        layers: [None, None],
        weapon: None,
        bar: None,
    }
}

/// A basic melee attack, neutral.
pub fn melee() -> SkillUse<'static> {
    SkillUse {
        skill: None,
        kind: AttackKind::Melee,
        element: Element::Neutral,
        basic: true,
        combo: false,
        secondary: false,
        effects: &[],
    }
}

/// A skill of `kind` and `element`.
pub fn skill(kind: AttackKind, element: Element) -> SkillUse<'static> {
    SkillUse {
        kind,
        element,
        basic: false,
        ..melee()
    }
}

/// The context of a hit at one cell.
pub fn context<'a>(attacker: Fighter<'a>, target: Fighter<'a>, skill: SkillUse<'a>) -> HitContext<'a> {
    HitContext {
        attacker,
        target,
        skill,
        distance: 1,
    }
}

/// A hit with forced rolls and the default constants.
pub fn forced(ctx: &HitContext<'_>, rolls: Forced) -> HitOutcome {
    hit(ctx, &Constants::default(), &mut { rolls }, &mut Off)
}

/// A hit with forced rolls and `constants`.
pub fn forced_with(ctx: &HitContext<'_>, constants: &Constants, rolls: Forced) -> HitOutcome {
    hit(ctx, constants, &mut { rolls }, &mut Off)
}

/// The least hit: lands, no crit, no procs, the least of every range.
pub const MIN: Forced = Forced::MIN;

/// An effect of a bucket, added.
pub fn bucket_effect(bucket: Bucket, value: i32, condition: Condition) -> Effect {
    Effect {
        what: EffectKind::Damage {
            bucket,
            op: Op::Add,
            value: Value::Flat(value),
        },
        when: Activation::Passive,
        condition,
        stacking: Stacking::Sum,
        status: Verification::Assumed,
        args: Args {
            first: Arg::Amount(Value::Flat(value)),
            second: Arg::None,
        },
        origin: Origin::Shell {
            option: ShellOption::DamagePct,
            value,
        },
    }
}

/// A conditional entry of a bucket.
pub fn conditional(bucket: Bucket, value: i32, condition: Condition) -> Entry {
    Entry {
        target: Target::Bucket(bucket),
        value,
        effect: bucket_effect(bucket, value, condition),
        contribution: 0,
    }
}

/// A proc that modifies the hit's `bucket` by `amount` with `chance`, on `event`.
pub fn modify_hit(bucket: Bucket, chance: i32, amount: i32, event: TriggerEvent) -> ProcEntry {
    let effect = Effect {
        what: EffectKind::Proc {
            chance: Value::Flat(chance),
            action: Action::ModifyHit(bucket),
        },
        when: Activation::Trigger(event),
        stacking: Stacking::UniquePerSource,
        args: Args {
            first: Arg::Chance(Value::Flat(chance)),
            second: Arg::Amount(Value::Flat(amount)),
        },
        ..bucket_effect(bucket, amount, Condition::None)
    };
    ProcEntry {
        effect,
        chance,
        amount,
        contribution: 3,
    }
}

/// `fighter` with `layer` as its first layer.
pub fn with_layer<'a>(mut fighter: Fighter<'a>, layer: &'a dyn Layer) -> Fighter<'a> {
    fighter.layers[0] = Some(layer);
    fighter
}
