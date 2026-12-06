//! [`hit`]: the formula, top to bottom (plan §8.3; `docs/spec/combat/damage.md` §2). Each step gathers what its stage
//! reads from the context and the constants, calls the stage, and reports it to the trace when tracing is on. Nothing
//! allocates.

use content::{
    AttackKind, Combine, CritMidpoint, Element, ElementTaken, Formula, HiddenDefencePlace, PvpDisplay, RoundingChoice,
};
use effects::{Bucket, Op, StatId, StateFlag, TriggerEvent};

use super::constants::{Constants, matrix_index};
use super::context::{Direction, Fighter, FighterKind, HitContext, Mode, Range};
use super::modifiers::{EMPTY_FIRED, FiredModifiers, Sums};
use super::outcome::{Actions, HitOutcome, Landing, Side, Values};
use super::procs::{Collected, roll_side, roll_skill};
use super::rolls::{Chance, Rolls};
use super::stages::{base, crit, defence, element, finish, hit as hit_stage, physical, share, type_a, type_b, upgrade};
use super::trace::{Input, RollKind, RollRecord, Rounding, Sink, StageRecord, Step, Trace};
use crate::stats::Target;

/// Reports a yes-or-no roll.
fn roll_chance(t: &mut Sink<'_>, kind: RollKind, chance: Chance, result: bool) {
    t.roll(&RollRecord {
        kind,
        source: None,
        low: i64::from(chance.get()),
        high: i64::from(Chance::SCALE),
        value: i64::from(result),
    });
}

/// Reports a roll in a range.
fn roll_range(t: &mut Sink<'_>, kind: RollKind, low: i32, high: i32, value: i32) {
    t.roll(&RollRecord {
        kind,
        source: None,
        low: i64::from(low),
        high: i64::from(high),
        value: i64::from(value),
    });
}

/// Reports a stage when tracing: `stage!(t, Step::X, Rounding::Floor, output, "name" => value, ...)`. The inputs are
/// built only when the trace records.
macro_rules! stage {
    ($t:expr, $step:expr, $rounding:expr, $out:expr $(, $name:literal => $value:expr)* $(,)?) => {
        if $t.on {
            $t.sink.stage(&StageRecord {
                step: $step,
                inputs: &[$(Input { name: $name, value: i64::from($value) }),*],
                output: i64::from($out),
                rounding: $rounding,
            });
        }
    };
}

/// The rounding of a switchable choice, for the trace.
const fn rounding(choice: RoundingChoice) -> Rounding {
    match choice {
        RoundingChoice::Floor => Rounding::Floor,
        RoundingChoice::Ceil => Rounding::Ceil,
    }
}

/// Whether a side holds a state: its layers' or its running buffs'.
fn has(fighter: &Fighter<'_>, flag: StateFlag) -> bool {
    fighter.states.contains(flag) || fighter.layers().any(|(_, layer)| layer.states().contains(flag))
}

/// The bucket or stat of an attack kind among three.
const fn by_kind<T: Copy>(kind: AttackKind, [melee, ranged, magic]: [T; 3]) -> T {
    match kind {
        AttackKind::Melee => melee,
        AttackKind::Ranged => ranged,
        AttackKind::Magic => magic,
    }
}

/// The bucket or stat of an element among four (none for neutral).
const fn by_element<T: Copy>(element: Element, [fire, water, light, shadow]: [T; 4]) -> Option<T> {
    match element {
        Element::Neutral => None,
        Element::Fire => Some(fire),
        Element::Water => Some(water),
        Element::Light => Some(light),
        Element::Shadow => Some(shadow),
    }
}

/// One hit: whether it lands, how much it deals, what it causes. Pure: everything comes from `ctx`, `constants` and
/// `rolls`; `trace` sees every stage, modifier and roll when it records.
pub fn hit(ctx: &HitContext<'_>, constants: &Constants, rolls: &mut dyn Rolls, trace: &mut dyn Trace) -> HitOutcome {
    let on = trace.enabled();
    let mut t = Sink { sink: trace, on };
    let switches = &constants.switches;
    let decrease = switches.decrease_rounding;
    let kind = ctx.skill.kind;
    let (a, d) = (&ctx.attacker, &ctx.target);
    let (att, tgt) = (Side::Attacker, Side::Target);
    let mut values = Values::default();

    // 0. Hit or miss. Morale is read without procs here (none has fired yet); its modifiers are traced as the
    // others are.
    let early = Sums::new(ctx, &EMPTY_FIRED);
    // Each side's `level + morale`, 0 for a side whose morale does not count (§2.10), as at Step 9.
    let counts_a = !has(a, StateFlag::MoraleNoEffect);
    let counts_d = !has(d, StateFlag::MoraleNoEffect) && !has(a, StateFlag::MoraleIgnoreTarget);
    let side_a = physical::morale_side(
        i32::from(a.level),
        early.stat(att, StatId::Morale, Step::Hit, &mut t),
        counts_a,
    );
    let side_d = physical::morale_side(
        i32::from(d.level),
        early.stat(tgt, StatId::Morale, Step::Hit, &mut t),
        counts_d,
    );
    let magic = kind == AttackKind::Magic;
    let chance = if magic || has(d, StateFlag::CannotDodge) {
        Chance::ALWAYS
    } else {
        let hit_flat = early
            .stat_extra(att, StatId::HitFlatAll, Step::Hit, &mut t)
            .saturating_add(early.stat_extra(
                att,
                by_kind(
                    kind,
                    [StatId::HitFlatMelee, StatId::HitFlatRanged, StatId::HitFlatMelee],
                ),
                Step::Hit,
                &mut t,
            ));
        let hit_rate = a.attack.hit.saturating_add(hit_flat);
        let hit_rate = super::stages::scale(
            hit_rate,
            early.stat(att, StatId::HitPct, Step::Hit, &mut t),
            RoundingChoice::Floor,
        );
        let dodge_flat = early.stat_extra(tgt, StatId::DodgeFlatAll, Step::Hit, &mut t)
            + early.stat_extra(
                tgt,
                by_kind(
                    kind,
                    [StatId::DodgeFlatMelee, StatId::DodgeFlatRanged, StatId::DodgeFlatMelee],
                ),
                Step::Hit,
                &mut t,
            );
        let dodge = super::stages::scale(
            d.defence.dodge_against(kind).saturating_add(dodge_flat),
            early.stat(tgt, StatId::DodgePct, Step::Hit, &mut t),
            RoundingChoice::Floor,
        );
        hit_stage::hit_chance(hit_rate, dodge, side_a, side_d, &constants.hit)
    };
    let landed = rolls.hit(chance);
    roll_chance(&mut t, RollKind::Hit, chance, landed);
    stage!(t, Step::Hit, Rounding::Floor, landed, "chance" => chance.get(), "magic" => magic);
    let mut fired = FiredModifiers::new();
    let mut actions = Actions::default();
    if !landed {
        let mut into = Collected {
            modifiers: &mut fired,
            actions: &mut actions,
        };
        roll_side(ctx, tgt, &[TriggerEvent::Dodge], rolls, &mut t, &mut into);
        return HitOutcome {
            landing: Landing::Miss,
            damage: 0,
            hp_loss: 0,
            values,
            actions,
        };
    }

    // 1. The crit roll: never for magic (every source).
    let crit_chance = if magic || has(a, StateFlag::CritNever) || has(d, StateFlag::CritNeverReceived) {
        Chance::NEVER
    } else if has(a, StateFlag::CritAlways) || has(d, StateFlag::CritAlwaysReceived) {
        Chance::ALWAYS
    } else {
        crit::crit_chance(
            a.attack
                .crit_chance
                .saturating_add(early.stat_extra(att, StatId::CritChance, Step::Crit, &mut t)),
            early.stat(tgt, StatId::CritReceivedChance, Step::Crit, &mut t),
            switches.crit_received_chance,
            constants.crit.max_chance,
        )
    };
    let crit = rolls.crit(crit_chance);
    roll_chance(&mut t, RollKind::Crit, crit_chance, crit);
    stage!(t, Step::Crit, Rounding::Floor, crit, "chance" => crit_chance.get());

    // Procs: the attacker's on attack, the skill's on its target, the target's on defence; each rolled once.
    let attacker_events = [
        TriggerEvent::Attack,
        if ctx.skill.basic {
            TriggerEvent::BasicAttack
        } else {
            TriggerEvent::AttackSkill
        },
    ];
    let target_events = [
        TriggerEvent::Defend,
        if crit {
            TriggerEvent::CritTaken
        } else {
            TriggerEvent::Defend
        },
        if ctx.skill.basic {
            TriggerEvent::Defend
        } else {
            TriggerEvent::SkillHitTaken
        },
        if ctx.skill.element == Element::Shadow {
            TriggerEvent::HitByShadow
        } else {
            TriggerEvent::Defend
        },
    ];
    {
        let mut into = Collected {
            modifiers: &mut fired,
            actions: &mut actions,
        };
        roll_side(ctx, att, &attacker_events, rolls, &mut t, &mut into);
        roll_skill(ctx, rolls, &mut t, &mut into);
        roll_side(ctx, tgt, &target_events, rolls, &mut t, &mut into);
    }
    stage!(t, Step::Procs, Rounding::Exact, actions.len() as u32, "dropped" => fired.dropped);
    let s = early.with_fired(&fired);

    // 2. The upgrade lead. Without a weapon (a monster) the whole damage is the weapon's part.
    let attack_level = if has(a, StateFlag::AttackLevelZero) {
        0
    } else {
        i32::from(a.attack.upgrade).saturating_add(s.stat(att, StatId::AttackLevel, Step::Upgrade, &mut t))
    };
    let defence_level = if has(d, StateFlag::DefenceLevelZero) {
        0
    } else {
        i32::from(d.defence.upgrade).saturating_add(s.stat(tgt, StatId::DefenceLevel, Step::Upgrade, &mut t))
    };
    let lead = upgrade::lead(attack_level, defence_level);
    let pct = i32::from(constants.upgrade_pct(lead.saturating_abs()));
    let (own, weapon) = match a.attack.weapon {
        Some(weapon) => (a.attack.own, weapon),
        None => (Range::default(), a.attack.own),
    };
    let before_upgrade = crit && switches.crit_midpoint == CritMidpoint::BeforeUpgrade;
    let weapon = if before_upgrade {
        upgrade::midpoint(weapon)
    } else {
        weapon
    };
    let raised = if lead > 0 { upgrade::raise(weapon, pct) } else { weapon };
    let armour_bonus = if lead < 0 {
        upgrade::armour_bonus(d.defence.armour_against(kind), pct)
    } else {
        0
    };
    stage!(t, Step::Upgrade, Rounding::Floor, pct,
        "attack_level" => attack_level, "defence_level" => defence_level, "lead" => lead,
        "weapon_min" => weapon.min, "weapon_max" => weapon.max, "raised_min" => raised.min,
        "raised_max" => raised.max, "armour_bonus" => armour_bonus);

    // 3. The crit midpoint, after the upgrade by default (V1).
    let weapon = if crit && !before_upgrade {
        upgrade::midpoint(raised)
    } else {
        raised
    };
    if crit {
        stage!(t, Step::CritMidpoint, Rounding::Floor, weapon.min, "min" => raised.min, "max" => raised.max);
    }

    // 4. The roll.
    let range = upgrade::rolled(own, weapon);
    let roll = rolls.range(range.min, range.max);
    roll_range(&mut t, RollKind::Range, range.min, range.max, roll);
    stage!(t, Step::Roll, Rounding::Exact, roll, "min" => range.min, "max" => range.max);
    values.roll = roll;

    // 5. The base attack G.
    let flat_kind = by_kind(
        kind,
        [
            StatId::AttackFlatMelee,
            StatId::AttackFlatRanged,
            StatId::AttackFlatMagic,
        ],
    );
    let flat = s
        .stat_extra(att, StatId::AttackFlatAll, Step::BaseFlat, &mut t)
        .saturating_add(s.stat_extra(att, flat_kind, Step::BaseFlat, &mut t))
        .saturating_add(s.stat_extra(att, StatId::AttackFlatWeapon, Step::BaseFlat, &mut t));
    let buckets = s
        .bucket(att, Bucket::BaseFlatAmbush, Step::BaseFlat, &mut t)
        .saturating_add(s.bucket(att, Bucket::BaseFlatVsHidden, Step::BaseFlat, &mut t))
        .saturating_add(s.bucket(att, Bucket::BaseFlatPerBuff, Step::BaseFlat, &mut t));
    let from_magic_defence = share(
        a.defence.total[2],
        s.bucket(att, Bucket::BaseFlatFromMagicDefence, Step::BaseFlat, &mut t),
    );
    let from_weapon = share(
        roll,
        s.bucket(att, Bucket::BaseFlatFromWeaponPct, Step::BaseFlat, &mut t),
    );
    let b0 = roll
        .saturating_add(flat)
        .saturating_add(buckets)
        .saturating_add(from_magic_defence)
        .saturating_add(from_weapon);
    stage!(t, Step::BaseFlat, Rounding::Floor, b0, "roll" => roll, "flat" => flat, "buckets" => buckets,
        "from_magic_defence" => from_magic_defence, "from_weapon" => from_weapon);

    let s_pct = s.bucket(att, Bucket::BaseSPct, Step::ShellPct, &mut t);
    let bonus = if a.kind == FighterKind::Monster && !switches.monster_plus15 {
        0
    } else {
        constants.base.bonus
    };
    let (b1, b2) = base::shell_and_bonus(b0, s_pct, bonus, switches.plus15, switches.s_pct_rounding);
    stage!(t, Step::ShellPct, rounding(switches.s_pct_rounding), b1, "b0" => b0, "s_pct" => s_pct,
        "inside" => switches.plus15 == content::Plus15::InsideSPct);
    stage!(t, Step::Plus15, Rounding::Exact, b2, "b1" => b1, "bonus" => bonus);

    let soft_pct = |t: &mut Sink<'_>| {
        s.bucket(att, Bucket::BaseSoft, Step::Soft, t).saturating_add(s.bucket(
            tgt,
            Bucket::BaseSoftReceived,
            Step::Soft,
            t,
        ))
    };
    // Soft damage before attack % (the calculator: `damage.md` §8.3); summed, both are one multiplier at attack %.
    let summed = switches.attack_pct_and_soft == Combine::Summed;
    let soft_own = if summed { 0 } else { soft_pct(&mut t) };
    let b3 = base::soft(b2, soft_own, switches.attack_pct_and_soft);
    stage!(t, Step::Soft, Rounding::Floor, b3, "b2" => b2, "soft_pct" => soft_own);

    let soft_summed = if summed { soft_pct(&mut t) } else { 0 };
    let attack_pct = s
        .bucket(att, Bucket::BaseAttackPctAll, Step::AttackPct, &mut t)
        .saturating_add(s.bucket(
            att,
            by_kind(
                kind,
                [
                    Bucket::BaseAttackPctMelee,
                    Bucket::BaseAttackPctRanged,
                    Bucket::BaseAttackPctMagic,
                ],
            ),
            Step::AttackPct,
            &mut t,
        ));
    let b4 = base::attack_pct(b3, attack_pct, soft_summed, switches.attack_pct_and_soft);
    stage!(t, Step::AttackPct, Rounding::Floor, b4, "b3" => b3, "attack_pct" => attack_pct,
        "soft_pct" => soft_summed);

    let mut factored = b4;
    for bucket in [
        Bucket::BaseFactorAll,
        by_kind(
            kind,
            [
                Bucket::BaseFactorMelee,
                Bucket::BaseFactorRanged,
                Bucket::BaseFactorMagic,
            ],
        ),
    ] {
        s.apart(
            att,
            Target::Bucket(bucket),
            Op::Multiply,
            Step::BaseFactor,
            &mut t,
            |n| {
                factored = base::factor(factored, n);
            },
        );
    }
    stage!(t, Step::BaseFactor, Rounding::Floor, factored, "b4" => b4);
    let g = factored;
    values.base = g;

    // 6. The defence V.
    let defence_flat = s
        .stat_extra(tgt, StatId::DefenceFlatAll, Step::Defence, &mut t)
        .saturating_add(s.stat_extra(
            tgt,
            by_kind(
                kind,
                [
                    StatId::DefenceFlatMelee,
                    StatId::DefenceFlatRanged,
                    StatId::DefenceFlatMagic,
                ],
            ),
            Step::Defence,
            &mut t,
        ));
    let mut nullified = false;
    for bucket in [
        Bucket::DefenceNullifyAll,
        by_kind(
            kind,
            [
                Bucket::DefenceNullifyMelee,
                Bucket::DefenceNullifyRanged,
                Bucket::DefenceNullifyMagic,
            ],
        ),
    ] {
        s.apart(tgt, Target::Bucket(bucket), Op::Set, Step::Defence, &mut t, |value| {
            nullified |= value != 0;
        });
    }
    let inputs = defence::DefenceInputs {
        defence: d.defence.against(kind).saturating_add(defence_flat),
        armour_bonus,
        buff_pct: s
            .bucket(tgt, Bucket::DefencePct, Step::Defence, &mut t)
            .saturating_add(s.bucket(
                tgt,
                by_kind(
                    kind,
                    [
                        Bucket::DefencePctMelee,
                        Bucket::DefencePctRanged,
                        Bucket::DefencePctMagic,
                    ],
                ),
                Step::Defence,
                &mut t,
            )),
        ignored_pct: s.bucket(att, Bucket::DefenceIgnore, Step::Defence, &mut t),
        shell_pct: s.bucket(tgt, Bucket::DefenceShellPct, Step::Defence, &mut t),
        nullified,
    };
    let mut buffed = defence::buffed(&inputs, decrease);
    for bucket in [
        Bucket::DefenceFactorAll,
        by_kind(
            kind,
            [
                Bucket::DefenceFactorMelee,
                Bucket::DefenceFactorRanged,
                Bucket::DefenceFactorMagic,
            ],
        ),
    ] {
        s.apart(tgt, Target::Bucket(bucket), Op::Multiply, Step::Defence, &mut t, |n| {
            buffed = base::factor(buffed, n);
        });
    }
    let v = defence::finished(buffed, &inputs, decrease);
    stage!(t, Step::Defence, rounding(decrease), v, "defence" => inputs.defence,
        "armour_bonus" => armour_bonus, "buff_pct" => inputs.buff_pct, "buffed" => buffed,
        "ignored_pct" => inputs.ignored_pct, "shell_pct" => inputs.shell_pct, "nullified" => nullified);
    values.defence = v;

    // 7. N, and the crit.
    let mut n = physical::physical(g, v);
    stage!(t, Step::Physical, Rounding::Exact, n, "base" => g, "defence" => v);
    if crit {
        let bonus = crit::crit_bonus(
            a.attack.crit_damage.saturating_add(s.bucket_extra(
                att,
                Bucket::PhysicalCritDamage,
                Step::CritDamage,
                &mut t,
            )),
            s.bucket(tgt, Bucket::PhysicalCritDamageReceived, Step::CritDamage, &mut t),
            switches.crit_received_damage,
        );
        let before = n;
        n = crit::crit_damage(n, bonus);
        stage!(t, Step::CritDamage, Rounding::Floor, n, "physical" => before, "bonus_pct" => bonus);
    }

    // 8. The hidden defence of a monster hit by a player, or by a companion under `mate_hidden_defence` (D120).
    let direction = ctx.direction();
    let hidden_applies = direction == Direction::PlayerToMonster
        || (direction == Direction::MateToMonster && switches.mate_hidden_defence);
    let hidden = if hidden_applies {
        Formula::band_value(&constants.hidden_defence, d.level)
    } else {
        0
    };
    let hidden_after_crit = switches.hidden_defence == HiddenDefencePlace::AfterCrit;
    if hidden > 0 && hidden_after_crit {
        let before = n;
        n = physical::less_hidden_defence(n, hidden);
        stage!(t, Step::HiddenDefence, Rounding::Exact, n, "physical" => before, "hidden" => hidden,
            "level" => d.level);
        values.level_correction = -hidden;
    }
    values.physical = n;

    // 9. Morale.
    // A side whose morale does not count adds neither its level nor its morale (§2.10).
    let morale_a = if counts_a {
        s.stat(att, StatId::Morale, Step::Morale, &mut t)
    } else {
        0
    };
    let morale_d = if counts_d {
        s.stat(tgt, StatId::Morale, Step::Morale, &mut t)
    } else {
        0
    };
    let m = physical::morale_side(i32::from(a.level), morale_a, counts_a).saturating_sub(physical::morale_side(
        i32::from(d.level),
        morale_d,
        counts_d,
    ));
    stage!(t, Step::Morale, Rounding::Exact, m, "attacker_level" => a.level, "attacker_morale" => morale_a,
        "target_level" => d.level, "target_morale" => morale_d, "attacker_counts" => counts_a,
        "target_counts" => counts_d);
    values.morale = m;

    // 10. Type B.
    let inside = switches.morale_in_type_b;
    let bracket = type_b::bracket(n, m, inside);
    let mut p = bracket;
    let taken = s
        .bucket(tgt, Bucket::PhysicalTakenAll, Step::TypeB, &mut t)
        .saturating_add(s.bucket(
            tgt,
            by_kind(
                kind,
                [
                    Bucket::PhysicalTakenMelee,
                    Bucket::PhysicalTakenRanged,
                    Bucket::PhysicalTakenMagic,
                ],
            ),
            Step::TypeB,
            &mut t,
        ));
    p = type_b::factor(p, taken, decrease);
    let combo = if ctx.skill.combo {
        s.bucket(tgt, Bucket::PhysicalComboTaken, Step::TypeB, &mut t)
    } else {
        0
    };
    p = type_b::factor(p, combo, decrease);
    let penalised = type_b::range_penalised(
        kind == AttackKind::Ranged,
        ctx.distance,
        &constants.range_penalty,
        has(a, StateFlag::RangePenaltyOff),
    );
    let range_pct = if penalised {
        i32::from(constants.range_penalty.pct)
    } else {
        0
    };
    p = type_b::factor(p, range_pct, decrease);
    let by_distance = s.bucket(att, Bucket::PhysicalRange, Step::TypeB, &mut t);
    p = type_b::factor(p, by_distance, decrease);
    let p2 = type_b::after(p, m, inside);
    stage!(t, Step::TypeB, rounding(decrease), p2, "bracket" => bracket, "morale_inside" => inside,
        "taken_pct" => taken, "combo_pct" => combo, "range_pct" => range_pct, "distance" => ctx.distance,
        "by_distance_pct" => by_distance);
    values.physical_after_b = p2;

    // 11. Element.
    let el = a.element;
    let nullified_element = by_element(
        el,
        [
            StateFlag::ElementNullifyFire,
            StateFlag::ElementNullifyWater,
            StateFlag::ElementNullifyLight,
            StateFlag::ElementNullifyShadow,
        ],
    )
    .is_some_and(|flag| has(a, flag))
        || has(a, StateFlag::ElementNullifyAll);
    let e = match by_element(el, [0, 1, 2, 3]) {
        Some(at) if !nullified_element => {
            let pick = |stats: [StatId; 4]| stats.get(at).copied().unwrap_or(stats[0]);
            let buckets = |list: [Bucket; 4]| list.get(at).copied().unwrap_or(list[0]);
            let rate = a
                .element_rate
                .saturating_add(s.stat_extra(att, StatId::ElementFairy, Step::Element, &mut t))
                .saturating_add(s.bucket(att, Bucket::ElementFairy, Step::Element, &mut t));
            let energies = s
                .stat(att, StatId::ElementEnergyAll, Step::Element, &mut t)
                .saturating_add(s.stat(
                    att,
                    pick([
                        StatId::ElementEnergyFire,
                        StatId::ElementEnergyWater,
                        StatId::ElementEnergyLight,
                        StatId::ElementEnergyShadow,
                    ]),
                    Step::Element,
                    &mut t,
                ));
            let resistance_nullified = has(d, StateFlag::ResistanceNullifyAll)
                || has(
                    d,
                    [
                        StateFlag::ResistanceNullifyFire,
                        StateFlag::ResistanceNullifyWater,
                        StateFlag::ResistanceNullifyLight,
                        StateFlag::ResistanceNullifyShadow,
                    ]
                    .get(at)
                    .copied()
                    .unwrap_or(StateFlag::ResistanceNullifyAll),
                );
            let resistance = if resistance_nullified {
                0
            } else {
                d.defence
                    .resistance(el)
                    .saturating_add(s.stat_extra(tgt, StatId::ResistanceAll, Step::Element, &mut t))
                    .saturating_add(s.stat_extra(
                        tgt,
                        pick([
                            StatId::ResistanceFire,
                            StatId::ResistanceWater,
                            StatId::ResistanceLight,
                            StatId::ResistanceShadow,
                        ]),
                        Step::Element,
                        &mut t,
                    ))
                    .saturating_sub(s.stat(att, StatId::ResistancePierceAll, Step::Element, &mut t))
                    .saturating_sub(s.stat(
                        att,
                        pick([
                            StatId::ResistancePierceFire,
                            StatId::ResistancePierceWater,
                            StatId::ResistancePierceLight,
                            StatId::ResistancePierceShadow,
                        ]),
                        Step::Element,
                        &mut t,
                    ))
            };
            let element_pct = s
                .bucket(att, Bucket::ElementPctAll, Step::Element, &mut t)
                .saturating_add(s.bucket(
                    att,
                    buckets([
                        Bucket::ElementPctFire,
                        Bucket::ElementPctWater,
                        Bucket::ElementPctLight,
                        Bucket::ElementPctShadow,
                    ]),
                    Step::Element,
                    &mut t,
                ));
            let taken_pct = if switches.element_taken == ElementTaken::Element {
                element_taken(&s, el, &mut t)
            } else {
                0
            };
            let inputs = element::ElementInputs {
                base: g,
                rate,
                energies,
                matches: ctx.skill.element == el,
                advantage_pct: i32::from(constants.advantage_pct(matrix_index(el), matrix_index(d.element))),
                resistance,
                element_pct,
                taken_pct,
            };
            let fairy = element::fairy(&inputs, switches.element_mismatch);
            let e0 = element::before_advantage(&inputs, fairy, switches.element_mismatch);
            let advantaged = element::advantage(e0, inputs.advantage_pct);
            let resisted = element::resisted(advantaged, resistance);
            let e = element::finished(resisted, &inputs, decrease);
            stage!(t, Step::Element, Rounding::Floor, e, "base" => g, "rate" => rate, "fairy" => fairy,
                "energies" => energies, "matches" => inputs.matches, "e0" => e0,
                "advantage_pct" => inputs.advantage_pct, "advantaged" => advantaged, "resistance" => resistance,
                "resisted" => resisted, "element_pct" => element_pct, "taken_pct" => taken_pct);
            e
        }
        _ => {
            stage!(t, Step::Element, Rounding::Exact, 0, "nullified" => nullified_element);
            0
        }
    };
    values.element = e;

    // 12. The sum.
    let sum = p2.saturating_add(e).max(0);
    stage!(t, Step::Sum, Rounding::Exact, sum, "physical" => p2, "element" => e);
    values.sum = sum;

    // 13. Type A: each kind its own multiplier.
    let pvp = ctx.mode() == Mode::Pvp;
    let mut total = sum;
    for bucket in type_a::KINDS {
        let side = match bucket {
            Bucket::TotalReceived
            | Bucket::TotalReceivedBelowUpgradeAll
            | Bucket::TotalReceivedBelowUpgradeMelee
            | Bucket::TotalReceivedBelowUpgradeRanged
            | Bucket::TotalReceivedBelowUpgradeMagic
            | Bucket::TotalPvpTaken
            | Bucket::TotalFinalCritReceived => tgt,
            _ => att,
        };
        let applies = match bucket {
            Bucket::TotalFinalCrit | Bucket::TotalFinalCritReceived => crit,
            Bucket::TotalPvpTaken => pvp,
            Bucket::TotalReceivedBelowUpgradeMelee => kind == AttackKind::Melee,
            Bucket::TotalReceivedBelowUpgradeRanged => kind == AttackKind::Ranged,
            Bucket::TotalReceivedBelowUpgradeMagic => kind == AttackKind::Magic,
            _ => true,
        };
        if !applies {
            continue;
        }
        let mut pct = s.bucket(side, bucket, Step::TypeA, &mut t);
        if bucket == Bucket::TotalPvpTaken {
            pct = pct.max(-i32::from(constants.pvp.taken_cap));
        }
        total = type_a::kind(total, pct, decrease);
    }
    if switches.element_taken == ElementTaken::Total && el != Element::Neutral {
        let pct = element_taken(&s, el, &mut t);
        total = type_a::kind(total, pct, decrease);
    }
    let pool = s
        .bucket(tgt, Bucket::TotalSoftDefenceAll, Step::TypeA, &mut t)
        .saturating_add(s.bucket(
            tgt,
            by_kind(
                kind,
                [
                    Bucket::TotalSoftDefenceMelee,
                    Bucket::TotalSoftDefenceRanged,
                    Bucket::TotalSoftDefenceMagic,
                ],
            ),
            Step::TypeA,
            &mut t,
        ));
    if pool != 0 {
        total = type_a::soft_defence(total, pool, decrease);
    }
    stage!(t, Step::TypeA, rounding(decrease), total, "sum" => sum, "soft_defence_pct" => pool);

    if hidden > 0 && !hidden_after_crit {
        let before = total;
        total = total.saturating_sub(hidden).max(0);
        stage!(t, Step::HiddenDefence, Rounding::Exact, total, "total" => before, "hidden" => hidden,
            "level" => d.level);
        values.level_correction = -hidden;
    }
    values.total = total;

    // 14. PvP: the share a player takes.
    let mut hp = total;
    if pvp {
        hp = finish::pvp(total, constants.pvp.damage_pct);
        stage!(t, Step::Pvp, Rounding::Floor, hp, "total" => total, "damage_pct" => constants.pvp.damage_pct);
    }

    // 15. The low-damage rule.
    let low = &constants.low_damage;
    if finish::is_low(hp, low) {
        let before = hp;
        hp = rolls.low_damage(low.min, low.max);
        roll_range(&mut t, RollKind::LowDamage, low.min, low.max, hp);
        stage!(t, Step::LowDamage, Rounding::Exact, hp, "before" => before, "threshold" => low.threshold);
    }

    // 16. A monster's level bonus on a player or a companion, after everything (research §4.2; D120).
    if matches!(direction, Direction::MonsterToPlayer | Direction::MonsterToMate) {
        let bonus = Formula::band_value(&constants.monster_bonus, a.level);
        if bonus > 0 {
            let before = hp;
            hp = hp.saturating_add(bonus);
            stage!(t, Step::MonsterBonus, Rounding::Exact, hp, "before" => before, "bonus" => bonus,
                "level" => a.level);
            values.level_correction = bonus;
        }
    }

    // 17. Setters and caps.
    let mut pct_max_hp = s.bucket_extra(att, Bucket::SetterPctMaxHp, Step::Setter, &mut t);
    s.apart(
        att,
        Target::Bucket(Bucket::SetterPctMaxHp),
        Op::Set,
        Step::Setter,
        &mut t,
        |pct| {
            pct_max_hp = pct_max_hp.max(pct);
        },
    );
    let mut cap: Option<i32> = None;
    let mut lower = |value: i32| {
        if value > 0 {
            cap = Some(cap.map_or(value, |cap| cap.min(value)));
        }
    };
    s.apart(
        att,
        Target::Bucket(Bucket::SetterCapDealt),
        Op::Cap,
        Step::Setter,
        &mut t,
        &mut lower,
    );
    if crit {
        s.apart(
            tgt,
            Target::Bucket(Bucket::SetterCritCapReceived),
            Op::Cap,
            Step::Setter,
            &mut t,
            &mut lower,
        );
    }
    if pct_max_hp > 0 || cap.is_some() {
        let before = hp;
        if pct_max_hp > 0 {
            hp = finish::pct_max_hp(hp, d.hp_max, pct_max_hp, switches.pct_max_hp);
        }
        hp = finish::capped(hp, cap);
        stage!(t, Step::Setter, Rounding::Floor, hp, "before" => before, "pct_max_hp" => pct_max_hp,
            "cap" => cap.unwrap_or(0));
    }

    // What `su` shows: the HP loss, or in PvP the whole damage when the halving is not shown.
    let damage = if pvp && switches.pvp_display == PvpDisplay::Full {
        total.max(hp)
    } else {
        hp
    };
    HitOutcome {
        landing: if crit { Landing::Crit } else { Landing::Normal },
        damage,
        hp_loss: hp,
        values,
        actions,
    }
}

/// The target's "element damage taken" for the attacker's element, percent.
fn element_taken(s: &Sums<'_, '_>, element: Element, t: &mut Sink<'_>) -> i32 {
    let tgt = Side::Target;
    let all = s.bucket(tgt, Bucket::ElementTakenAll, Step::Element, t);
    let own = by_element(
        element,
        [
            Bucket::ElementTakenFire,
            Bucket::ElementTakenWater,
            Bucket::ElementTakenLight,
            Bucket::ElementTakenShadow,
        ],
    )
    .map_or(0, |bucket| s.bucket(tgt, bucket, Step::Element, t));
    all.saturating_add(own)
}
