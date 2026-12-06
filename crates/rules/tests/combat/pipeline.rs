//! Whole hits (`docs/spec/combat/damage.md` §2): the worked examples end to end, the owner's placements, each
//! direction, the rolls and the trace.

use content::{AttackKind, Element, HiddenDefencePlace, PvpDisplay};
use effects::{Bucket, Condition, StatId, StateFlag, TriggerEvent};
use rules::combat::{
    Constants, Enumerate, FighterKind, Forced, Landing, Off, Pick, Plain, Range, Recorded, SeededRolls, Side, Step,
    Via, hit,
};
use rules::stats::StateSet;

use super::support::{
    MIN, conditional, context, forced, forced_with, melee, modify_hit, monster, player, skill, with_layer,
};

/// V1's 656–730 example end to end: a +7 weapon of 398–443 against a +0 monster below level 45 with no defence, no
/// morale: 656 + 15 = 671 to 730 + 15 = 745.
#[test]
fn the_upgrade_example_end_to_end() {
    let ctx = context(player(30, 0, Range { min: 398, max: 443 }, 7), monster(30, 0), melee());
    let least = forced(&ctx, MIN);
    assert_eq!((least.landing, least.damage), (Landing::Normal, 671));
    assert_eq!(least.values.roll, 656);
    let most = forced(
        &ctx,
        Forced {
            crit: false,
            procs: false,
            ..Forced::MAX
        },
    );
    assert_eq!(most.damage, 745);
}

/// The damage research's S7 measured hit end to end: base 336 (321 + 15) on 0 defence, a level-99 attacker on a
/// level-15 neutral monster (morale 84), fire fairy 80 %, 70 fire energy: 336 + 84 + 543 = 963.
#[test]
fn the_measured_hit_end_to_end() {
    let energy = Plain::new().stat(StatId::ElementEnergyFire, 70);
    let mut attacker = with_layer(player(99, 0, Range { min: 321, max: 321 }, 0), &energy);
    attacker.element = Element::Fire;
    attacker.element_rate = 80;
    let ctx = context(attacker, monster(15, 0), skill(AttackKind::Melee, Element::Fire));
    let outcome = forced(&ctx, MIN);
    assert_eq!(outcome.values.base, 336);
    assert_eq!(outcome.values.morale, 84);
    assert_eq!(outcome.values.element, 543);
    assert_eq!(outcome.damage, 963);
}

/// The owner's decision: the hidden defence is subtracted right after the crit, so it never eats element or type A.
/// A level-57 monster: 114.
#[test]
fn hidden_defence_comes_off_the_physical_damage_after_the_crit() {
    let potion = Plain::new().bucket(Bucket::TotalCommon, 20);
    let attacker = with_layer(player(57, 0, Range { min: 485, max: 485 }, 0), &potion);
    let ctx = context(attacker, monster(57, 0), melee());
    let after_crit = forced(&ctx, MIN);
    // (500 − 114) × 1.2 = 463.2.
    assert_eq!(after_crit.values.physical, 386);
    assert_eq!(after_crit.values.level_correction, -114);
    assert_eq!(after_crit.damage, 463);
    let mut at_end = Constants::default();
    at_end.switches.hidden_defence = HiddenDefencePlace::AtEnd;
    // 500 × 1.2 − 114 = 486: the potion's 20 % of 114 is the difference the research's test reads.
    assert_eq!(forced_with(&ctx, &at_end, MIN).damage, 486);
}

/// D120: a companion hits a monster through the player → monster stages; the monster's hidden defence applies under
/// `mate_hidden_defence` (`Assumed`), else the hit keeps it.
#[test]
fn a_companion_meets_the_hidden_defence_behind_its_switch() {
    let mut attacker = player(57, 0, Range { min: 500, max: 500 }, 0);
    attacker.kind = FighterKind::Mate;
    let ctx = context(attacker, monster(57, 0), melee());
    assert_eq!(ctx.direction(), rules::combat::Direction::MateToMonster);
    let on = forced(&ctx, MIN);
    assert_eq!(on.values.level_correction, -114);
    let mut off = Constants::default();
    off.switches.mate_hidden_defence = false;
    let without = forced_with(&ctx, &off, MIN);
    assert_eq!(without.values.level_correction, 0);
    assert_eq!(without.damage, on.damage + 114);
}

/// D120: a monster hits a companion through the monster → player stages, its level bonus included.
#[test]
fn a_monster_adds_its_level_bonus_on_a_companion() {
    let mut attacker = monster(65, 0);
    attacker.attack.own = Range { min: 0, max: 0 };
    let mut target = player(65, 0, Range::default(), 0);
    target.kind = FighterKind::Mate;
    target.defence.total = [1000; 3];
    let ctx = context(attacker, target, melee());
    assert_eq!(ctx.direction(), rules::combat::Direction::MonsterToMate);
    assert_eq!(forced(&ctx, MIN).damage, 1 + 325);
}

/// D120: an effect for the holder's companions (BCard 104.4, "damage dealt by NosMates") counts on a companion's
/// side only.
#[test]
fn the_mates_condition_holds_for_a_companion_only() {
    let mut layer = Plain::new();
    layer
        .conditional
        .push(conditional(Bucket::TotalCommon, 50, Condition::Mates));
    let damage = |kind| {
        let mut attacker = with_layer(player(30, 0, Range { min: 985, max: 985 }, 0), &layer);
        attacker.kind = kind;
        forced(&context(attacker, monster(30, 0), melee()), MIN).damage
    };
    assert_eq!(damage(FighterKind::Player), 1000);
    assert_eq!(damage(FighterKind::Mate), 1500);
}

/// Owner's decision: shell S-% (and race shells) before defence, rounded up, before the +15.
#[test]
fn shell_pct_and_race_shells_apply_before_defence() {
    let mut shells = Plain::new().bucket(Bucket::BaseSPct, 10);
    shells
        .conditional
        .push(conditional(Bucket::BaseSPct, 5, Condition::TargetPlant));
    shells
        .conditional
        .push(conditional(Bucket::BaseSPct, 50, Condition::TargetAnimal));
    let attacker = with_layer(player(30, 0, Range { min: 101, max: 101 }, 0), &shells);
    // A low-level plant: S-% 15. ⌈101 × 1.15⌉ = 117, + 15 = 132, − 100 defence = 32.
    let ctx = context(attacker, monster(30, 100), melee());
    let outcome = forced(&ctx, MIN);
    assert_eq!(outcome.values.base, 132);
    assert_eq!(outcome.damage, 32);
}

/// Owner's decision (R8): kinds of "all attacks +X %" multiply, values within a kind add.
#[test]
fn type_a_kinds_multiply_in_a_hit() {
    let mut layer = Plain::new()
        .bucket(Bucket::TotalCommon, 50)
        .bucket(Bucket::TotalFamily, 10);
    layer
        .conditional
        .push(conditional(Bucket::TotalCommon, 10, Condition::Pve));
    let attacker = with_layer(player(30, 0, Range { min: 985, max: 985 }, 0), &layer);
    let ctx = context(attacker, monster(30, 0), melee());
    // 1000 × 1.6 (one kind) × 1.1 (another) = 1760.
    assert_eq!(forced(&ctx, MIN).damage, 1760);
}

/// Owner's decision: the range penalty and the boss reduction also cut morale.
#[test]
fn the_range_penalty_cuts_physical_damage_and_morale() {
    let ctx = |distance| {
        let mut ctx = context(
            player(50, 0, Range { min: 85, max: 85 }, 0),
            monster(40, 0),
            skill(AttackKind::Ranged, Element::Neutral),
        );
        ctx.distance = distance;
        ctx
    };
    // N = 100, M = 10: at 1 cell (100 + 10) × 0.7 = 77; at 3 cells 110.
    assert_eq!(forced(&ctx(1), MIN).damage, 77);
    assert_eq!(forced(&ctx(3), MIN).damage, 110);
    let mut outside = Constants::default();
    outside.switches.morale_in_type_b = false;
    assert_eq!(forced_with(&ctx(1), &outside, MIN).damage, 80);
}

/// Magic never misses and never crits (every source), whatever the rolls say.
#[test]
fn magic_never_misses_and_never_crits() {
    let ctx = context(
        player(30, 0, Range { min: 100, max: 100 }, 0),
        monster(30, 0),
        skill(AttackKind::Magic, Element::Neutral),
    );
    let outcome = forced(
        &ctx,
        Forced {
            hit: false,
            crit: true,
            ..Forced::EXPECTED
        },
    );
    assert_eq!(outcome.landing, Landing::Normal);
    // A melee hit with the same rolls misses.
    let melee_ctx = context(player(30, 0, Range { min: 100, max: 100 }, 0), monster(30, 0), melee());
    let missed = forced(
        &melee_ctx,
        Forced {
            hit: false,
            ..Forced::EXPECTED
        },
    );
    assert_eq!(
        (missed.landing, missed.damage, missed.hit_mode(false)),
        (Landing::Miss, 0, 1)
    );
}

/// A crit: the least roll is the middle after the upgrade (V1), then the crit damage on N.
#[test]
fn a_crit_takes_the_midpoint_and_multiplies_the_physical_damage() {
    let mut attacker = player(30, 0, Range { min: 100, max: 201 }, 0);
    attacker.attack.crit_chance = 10;
    attacker.attack.crit_damage = 50;
    let ctx = context(attacker, monster(30, 0), melee());
    let outcome = forced(
        &ctx,
        Forced {
            crit: true,
            ..Forced::MIN
        },
    );
    assert_eq!(outcome.landing, Landing::Crit);
    // Midpoint 150, + 15 = 165, × 1.5 = 247.
    assert_eq!(outcome.values.roll, 150);
    assert_eq!(outcome.damage, 247);
    assert_eq!(outcome.hit_mode(false), 3);
    assert_eq!(outcome.hit_mode(true), 6);
}

/// Monster → player: the monster's level bonus after everything, after the low-damage rule (research §4.2).
#[test]
fn a_monster_adds_its_level_bonus_after_the_low_damage_rule() {
    let mut attacker = monster(65, 0);
    attacker.attack.own = Range { min: 0, max: 0 };
    let mut target = player(65, 0, Range::default(), 0);
    target.defence.total = [1000; 3];
    let ctx = context(attacker, target, melee());
    let least = forced(&ctx, MIN);
    // 0 damage → the low-damage roll's least, 1, then + 65 × 5.
    assert_eq!(least.damage, 1 + 325);
    assert_eq!(least.values.level_correction, 325);
    let most = forced(
        &ctx,
        Forced {
            low_damage: Pick::Max,
            ..MIN
        },
    );
    assert_eq!(most.damage, 5 + 325);
}

/// PvP: the target takes half; `su` shows the half by default, the whole hit when switched (research §6.2).
#[test]
fn pvp_halves_the_damage() {
    let mut target = player(30, 0, Range::default(), 0);
    target.kind = FighterKind::Player;
    let ctx = context(player(30, 0, Range { min: 185, max: 185 }, 0), target, melee());
    let halved = forced(&ctx, MIN);
    assert_eq!((halved.damage, halved.hp_loss), (100, 100));
    let mut shown = Constants::default();
    shown.switches.pvp_display = PvpDisplay::Full;
    let full = forced_with(&ctx, &shown, MIN);
    assert_eq!((full.damage, full.hp_loss), (200, 100));
}

/// PvP damage received is reduced by at most 75 % (the client's own text).
#[test]
fn pvp_damage_received_is_capped_at_75_pct() {
    let guard = Plain::new().bucket(Bucket::TotalPvpTaken, -90);
    let target = with_layer(player(30, 0, Range::default(), 0), &guard);
    let ctx = context(player(30, 0, Range { min: 385, max: 385 }, 0), target, melee());
    // 400 × 0.25 = 100, halved: 50.
    assert_eq!(forced(&ctx, MIN).damage, 50);
}

/// A proc of soft damage ("bon", 8.1) fires per source and raises the base before defence; rolled once.
#[test]
fn a_soft_damage_proc_raises_the_base() {
    let mut bon = Plain::new();
    bon.procs
        .push(modify_hit(Bucket::BaseSoft, 30, 10, TriggerEvent::Attack));
    let attacker = with_layer(player(30, 0, Range { min: 185, max: 185 }, 0), &bon);
    let ctx = context(attacker, monster(30, 0), melee());
    assert_eq!(forced(&ctx, MIN).damage, 200, "procs off");
    let fired = forced(&ctx, Forced { procs: true, ..MIN });
    assert_eq!(fired.values.base, 220);
    assert!(fired.actions.is_empty(), "a hit modifier is not an action");
}

/// Every outcome of a hit, enumerated: a range of 3 values with a 30 % crit gives 6 outcomes whose chances add to 1.
#[test]
fn enumerating_the_rolls_gives_every_outcome_and_its_chance() {
    let mut attacker = player(30, 0, Range { min: 100, max: 102 }, 0);
    attacker.attack.crit_chance = 30;
    attacker.attack.crit_damage = 100;
    let mut target = monster(30, 0);
    target.states = StateSet::default().with(StateFlag::CannotDodge);
    let ctx = context(attacker, target, melee());
    let mut rolls = Enumerate::new();
    let mut seen = Vec::new();
    let mut total = 0.0;
    loop {
        let outcome = hit(&ctx, &Constants::default(), &mut rolls, &mut Off);
        total += rolls.probability();
        seen.push((outcome.landing, outcome.damage));
        if !rolls.advance() {
            break;
        }
    }
    seen.sort_by_key(|&(landing, damage)| (landing == Landing::Crit, damage));
    // Normal 115..=117; crit: the least is the midpoint 101: 116..=117, doubled.
    assert_eq!(
        seen,
        [
            (Landing::Normal, 115),
            (Landing::Normal, 116),
            (Landing::Normal, 117),
            (Landing::Crit, 232),
            (Landing::Crit, 234),
        ]
    );
    assert!((total - 1.0).abs() < 1e-9, "{total}");
}

/// The same seed gives the same hits; the rolls of the game come from the shard's generator.
#[test]
fn seeded_rolls_are_deterministic() {
    let mut attacker = player(30, 0, Range { min: 100, max: 200 }, 0);
    attacker.attack.crit_chance = 20;
    attacker.attack.crit_damage = 50;
    let ctx = context(attacker, monster(30, 10), melee());
    let run = |seed: u64| {
        let mut state = seed;
        let mut rolls = SeededRolls::new(move |bound| {
            state = state
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (state >> 33) % bound.max(1)
        });
        (0..50)
            .map(|_| hit(&ctx, &Constants::default(), &mut rolls, &mut Off).damage)
            .collect::<Vec<_>>()
    };
    assert_eq!(run(7), run(7));
    assert_ne!(run(7), run(8));
}

/// The trace sees every stage in order and every modifier with its source, and tracing changes nothing.
#[test]
fn the_trace_records_stages_and_modifiers_without_changing_the_hit() {
    let mut shells = Plain::new().bucket(Bucket::BaseSPct, 10);
    shells
        .conditional
        .push(conditional(Bucket::BaseSPct, 5, Condition::TargetPlant));
    let attacker = with_layer(player(57, 0, Range { min: 101, max: 101 }, 0), &shells);
    let ctx = context(attacker, monster(57, 10), melee());
    let mut recorded = Recorded::new();
    let traced = hit(&ctx, &Constants::default(), &mut { Forced::MIN }, &mut recorded);
    assert_eq!(traced, forced(&ctx, MIN));
    let steps: Vec<Step> = recorded.stages().map(|stage| stage.step).collect();
    let mut sorted = steps.clone();
    sorted.sort();
    assert_eq!(steps, sorted, "stages in pipeline order");
    for step in [
        Step::Hit,
        Step::Crit,
        Step::Roll,
        Step::ShellPct,
        Step::Defence,
        Step::HiddenDefence,
        Step::TypeA,
    ] {
        assert!(steps.contains(&step), "{step:?} in {steps:?}");
    }
    let shell = recorded.stage(Step::ShellPct).unwrap();
    assert_eq!(shell.output, 117);
    let modifier = recorded
        .modifiers()
        .find(|modifier| modifier.via == Via::Conditional)
        .unwrap();
    assert_eq!(
        (modifier.step, modifier.source.side, modifier.value),
        (Step::ShellPct, Side::Attacker, 5)
    );
    assert!(recorded.rolls().count() >= 3, "hit, crit and the range");
}

/// Off records nothing, and Recorded allocates only while tracing: the pipeline's own buffers are fixed.
#[test]
fn trace_off_records_nothing() {
    let ctx = context(player(30, 0, Range { min: 100, max: 100 }, 0), monster(30, 0), melee());
    let mut off = Off;
    let _ = hit(&ctx, &Constants::default(), &mut { Forced::MIN }, &mut off);
    assert_eq!(off, Off);
}

/// Each weapon's shell counts for that weapon only (Phase 4's sheet keeps them apart): a swordsman's crossbow shell
/// (S-% +500 always, +500 against plants) leaves his sword hits as they are, and counts for a hit with the crossbow.
#[test]
fn a_weapon_shell_counts_for_its_own_weapon_only() {
    use crate::stats::support::{TestGear, Worn, sheet_on, synthetic, with};
    use ids::{Class, EquipSlot};
    let shells = String::from_utf8(synthetic().source().file("upgrades/shells.toml").unwrap().to_vec()).unwrap();
    let content = with(&[(
        "upgrades/shells.toml",
        &format!("{shells}\n[[option]]\nid = 2\ntext = 1\nranges = {{ c = [1, 600] }}\n"),
    )]);
    let sword = || Worn::new(EquipSlot::MainWeapon, 1).shell(2, 10).shell(9, 10);
    let crossbow = Worn::new(EquipSlot::SecondaryWeapon, 74).shell(2, 500).shell(9, 500);
    let alone = sheet_on(&content, Class::Swordsman, 30, &TestGear::wearing([sword()]));
    let both = sheet_on(&content, Class::Swordsman, 30, &TestGear::wearing([sword(), crossbow]));
    let hit_with = |sheet: &rules::stats::StatSheet, secondary: bool| {
        let profile = if secondary { sheet.secondary() } else { sheet.main() };
        let mut attacker = rules::combat::Fighter::player(sheet, profile, 1000);
        attacker.weapon = Some(u8::from(secondary));
        forced(&context(attacker, monster(30, 0), melee()), MIN)
    };
    assert_eq!(hit_with(&both, false).values, hit_with(&alone, false).values);
    assert!(hit_with(&both, true).values.base > hit_with(&alone, true).values.base);
}

/// A secondary weapon whose shell lines are all conditional (here only "against plants") still counts for its own
/// weapon only: a sword hit on a plant deals what it deals without the crossbow.
#[test]
fn a_weapon_shell_of_conditional_lines_only_counts_for_its_own_weapon_only() {
    use crate::stats::support::{TestGear, Worn, sheet_on, synthetic};
    use ids::{Class, EquipSlot};
    let content = synthetic();
    let sword = || Worn::new(EquipSlot::MainWeapon, 1);
    let crossbow = Worn::new(EquipSlot::SecondaryWeapon, 74).shell(9, 500);
    let alone = sheet_on(content, Class::Swordsman, 30, &TestGear::wearing([sword()]));
    let both = sheet_on(content, Class::Swordsman, 30, &TestGear::wearing([sword(), crossbow]));
    let hit_with = |sheet: &rules::stats::StatSheet, secondary: bool| {
        let profile = if secondary { sheet.secondary() } else { sheet.main() };
        let mut attacker = rules::combat::Fighter::player(sheet, profile, 1000);
        attacker.weapon = Some(u8::from(secondary));
        // `monster` is a low-level plant (race 0, sub-race 0).
        forced(&context(attacker, monster(30, 0), melee()), MIN)
    };
    assert_eq!(hit_with(&both, false).values, hit_with(&alone, false).values);
    assert_eq!(hit_with(&both, false).damage, hit_with(&alone, false).damage);
    assert!(hit_with(&both, true).damage > hit_with(&alone, true).damage);
}

/// The miss chance of a hit, from its enumerated outcomes.
fn miss_chance(ctx: &rules::combat::HitContext<'_>) -> f64 {
    let mut rolls = Enumerate::new();
    let mut missed = 0.0;
    loop {
        if hit(ctx, &Constants::default(), &mut rolls, &mut Off).landing == Landing::Miss {
            missed += rolls.probability();
        }
        if !rolls.advance() {
            break;
        }
    }
    missed
}

/// `damage.md` §2.10: a side under `morale.no_effect`, or the target under the attacker's `morale.ignore_target`,
/// counts 0 for its whole `level + morale`, at Step 9 and at Step 0 alike. A level-99 attacker on a level-15 monster:
/// morale 84, or 99 when the monster's side does not count; and the hit is surer.
#[test]
fn morale_states_drop_the_whole_side_term() {
    let attacker = || player(99, 0, Range { min: 321, max: 321 }, 0);
    let plain = context(attacker(), monster(15, 0), melee());
    assert_eq!(forced(&plain, MIN).values.morale, 84);
    let mut ignoring = attacker();
    ignoring.states = StateSet::default().with(StateFlag::MoraleIgnoreTarget);
    let ignored = context(ignoring, monster(15, 0), melee());
    assert_eq!(forced(&ignored, MIN).values.morale, 99);
    let mut numb = monster(15, 0);
    numb.states = StateSet::default().with(StateFlag::MoraleNoEffect);
    let numbed = context(attacker(), numb, melee());
    assert_eq!(forced(&numbed, MIN).values.morale, 99);
    // Step 0 reads the same terms: a target whose side counts 0 is easier to hit.
    let mut even = player(60, 0, Range { min: 10, max: 10 }, 0);
    even.attack.hit = 100;
    let against = |numb: bool| {
        let mut target = monster(60, 0);
        target.defence.dodge = [100, 100];
        if numb {
            target.states = StateSet::default().with(StateFlag::MoraleNoEffect);
        }
        miss_chance(&context(even, target, melee()))
    };
    assert!(against(true) < against(false), "{} < {}", against(true), against(false));
}
