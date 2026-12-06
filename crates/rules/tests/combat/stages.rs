//! Each stage's rounding at its boundaries, and the worked examples of the damage research (`docs/spec/combat/
//! damage.md` §2, §5). The numbers are invented unless a source is named.

use content::{
    Combine, CritReceivedChance, CritReceivedDamage, DEFAULT_LEVEL_BANDS, Formula, HitConstants, LowDamage, Mismatch,
    PctMaxHp, Plus15, RangePenalty, RoundingChoice,
};
use rules::combat::Range;
use rules::combat::stages::{
    base, crit, defence, divide, element, finish, hit, physical, scale, scale_rounded, type_a, type_b, upgrade,
};

const FLOOR: RoundingChoice = RoundingChoice::Floor;
const CEIL: RoundingChoice = RoundingChoice::Ceil;

#[test]
fn scaling_floors_increases_and_rounds_decreases_as_switched() {
    // 199 × 1.5 = 298.5.
    assert_eq!(scale(199, 50, FLOOR), 298);
    assert_eq!(scale(199, 50, CEIL), 298, "an increase always floors");
    // 101 × 0.7 = 70.7: down by default, up with the 2024 guide's rounding.
    assert_eq!(scale(101, -30, FLOOR), 70);
    assert_eq!(scale(101, -30, CEIL), 71);
    // Exact values stay.
    assert_eq!(scale(100, -30, CEIL), 70);
    assert_eq!(scale(100, 0, CEIL), 100);
    // Negative values floor toward negative infinity: −10 × 1.15 = −11.5.
    assert_eq!(scale(-10, 15, FLOOR), -12);
    assert_eq!(divide(-7, 2, CEIL), -3);
    // No overflow.
    assert_eq!(scale(i32::MAX, 1000, FLOOR), i32::MAX);
}

/// Research §4.4: S-% rounds up (V1 13:11) or down; 101 × 1.15 = 116.15.
#[test]
fn shell_pct_rounds_up_by_default_and_down_when_switched() {
    assert_eq!(scale_rounded(101, 15, CEIL), 117);
    assert_eq!(scale_rounded(101, 15, FLOOR), 116);
    assert_eq!(scale_rounded(100, 20, CEIL), 120, "no extra point on an exact value");
}

/// Research §4.4, "+15 inside or outside the S-% bracket": B0 = 100, S-% 20: ⌈120⌉ + 15 = 135, or ⌊115 × 1.2⌋ = 138.
#[test]
fn the_plus_15_goes_after_s_pct_or_inside_it() {
    assert_eq!(base::shell_and_bonus(100, 20, 15, Plus15::AfterSPct, CEIL), (120, 135));
    assert_eq!(
        base::shell_and_bonus(100, 20, 15, Plus15::InsideSPct, FLOOR),
        (138, 138)
    );
}

/// Research §4.4, "103.x and soft": soft 10 % then tattoo 5 % on 200: ×1.1 then ×1.05 (231), or ×1.15 (230).
#[test]
fn soft_and_attack_pct_are_two_multipliers_or_one() {
    let soft = base::soft(200, 10, Combine::Separate);
    assert_eq!(soft, 220);
    assert_eq!(base::attack_pct(soft, 5, 10, Combine::Separate), 231);
    let soft = base::soft(200, 10, Combine::Summed);
    assert_eq!(soft, 200, "counted at attack %");
    assert_eq!(base::attack_pct(soft, 5, 10, Combine::Summed), 230);
}

/// Soft damage before attack %, each floored (the calculator: `evidence/combat/base/calculator.toml`,
/// `attack_pct_and_soft_1001` and `_1014`): +15 % soft then +35 % on 1026 gives 1591 (attack % first: 1592).
#[test]
fn soft_damage_comes_before_attack_pct() {
    let soft = base::soft(1026, 15, Combine::Separate);
    assert_eq!(soft, 1179);
    assert_eq!(base::attack_pct(soft, 35, 0, Combine::Separate), 1591);
    assert_eq!(
        base::attack_pct(base::soft(1039, 15, Combine::Separate), 35, 0, Combine::Separate),
        1611
    );
}

#[test]
fn factors_multiply_or_divide() {
    assert_eq!(base::factor(101, 2), 202);
    assert_eq!(base::factor(101, -2), 50);
    assert_eq!(base::factor(101, 0), 101);
}

/// V1 (2:26–4:29): a 398–443 weapon at a +7 lead (65 %) deals 656–730: each end floored.
#[test]
fn the_upgrade_lead_raises_each_end_of_the_weapon_floored() {
    let raised = upgrade::raise(Range { min: 398, max: 443 }, 65);
    assert_eq!(raised, Range { min: 656, max: 730 });
    assert_eq!(Formula::default().upgrade_pct(7), 65);
    assert_eq!(Formula::default().upgrade_pct(10), 200);
    assert_eq!(Formula::default().upgrade_pct(13), 300);
    assert_eq!(
        Formula::default().upgrade_pct(20),
        300,
        "beyond the table: its last value"
    );
    assert_eq!(Formula::default().upgrade_pct(-3), 0);
    // The armour gains ⌊armour × T⌋ on a negative lead: 101 × 0.15 = 15.15.
    assert_eq!(upgrade::armour_bonus(101, 15), 15);
    assert_eq!(upgrade::lead(7, 2), 5);
}

/// Research §4.1 step 3: a crit's least roll is the middle of the range, rounded down.
#[test]
fn the_crit_midpoint_floors() {
    assert_eq!(upgrade::midpoint(Range { min: 656, max: 730 }).min, 693);
    assert_eq!(upgrade::midpoint(Range { min: 1, max: 2 }).min, 1);
    assert_eq!(upgrade::midpoint(Range { min: 5, max: 5 }), Range { min: 5, max: 5 });
}

/// Research Q-new-2: a target's "chance of receiving a crit" adds (20 + 50 = 70) or multiplies (20 × 1.5 = 30).
#[test]
fn crit_received_chance_adds_or_multiplies() {
    assert_eq!(crit::crit_chance(20, 50, CritReceivedChance::Add, 100).get(), 7000);
    assert_eq!(crit::crit_chance(20, 50, CritReceivedChance::Multiply, 100).get(), 3000);
    assert_eq!(
        crit::crit_chance(80, 50, CritReceivedChance::Add, 100).get(),
        10_000,
        "at most the cap"
    );
    assert_eq!(
        crit::crit_chance(10, -50, CritReceivedChance::Add, 100).get(),
        0,
        "never below 0"
    );
}

/// V1 8:19: a boss's "crit damage −50 %" is subtracted from the crit damage; then `⌊N × (1 + bonus)⌋`.
#[test]
fn crit_damage_received_subtracts_and_the_crit_floors() {
    assert_eq!(crit::crit_bonus(150, -50, CritReceivedDamage::Add), 100);
    assert_eq!(crit::crit_bonus(150, -50, CritReceivedDamage::Multiply), 75);
    assert_eq!(crit::crit_bonus(30, -50, CritReceivedDamage::Add), 0, "never below 0");
    assert_eq!(crit::crit_damage(101, 55), 156);
    assert_eq!(crit::crit_damage(100, 100), 200);
}

/// The 2011 guide's defence example (research Q-new-8): 101 → 126 (buffs +25 %) → 151 (shell +20 %), two floors.
#[test]
fn defence_floors_the_buff_group_and_the_shell_group_apart() {
    let inputs = defence::DefenceInputs {
        defence: 101,
        buff_pct: 25,
        shell_pct: 20,
        ..defence::DefenceInputs::default()
    };
    let buffed = defence::buffed(&inputs, FLOOR);
    assert_eq!(buffed, 126);
    assert_eq!(defence::finished(buffed, &inputs, FLOOR), 151);
    let nullified = defence::DefenceInputs {
        nullified: true,
        ..inputs
    };
    assert_eq!(defence::buffed(&nullified, FLOOR), 0);
    let ignored = defence::DefenceInputs {
        ignored_pct: 100,
        ..inputs
    };
    assert_eq!(defence::finished(126, &ignored, FLOOR), 0);
    let negative = defence::DefenceInputs {
        defence: -50,
        ..defence::DefenceInputs::default()
    };
    assert_eq!(defence::finished(-50, &negative, FLOOR), 0, "never below 0");
}

#[test]
fn physical_damage_and_hidden_defence_never_go_below_zero() {
    assert_eq!(physical::physical(10, 20), 0);
    assert_eq!(physical::physical(20, 10), 10);
    assert_eq!(physical::less_hidden_defence(100, 114), 0);
    assert_eq!(physical::morale(15, 0, 99, 0), -84);
}

/// V1 5:19, 7:58: a level-57 monster's hidden defence is 114. The bands: ×0 below 45, ×1 from 45, ×2 from 56, ×5
/// from 65 (research §4.1 step 8).
#[test]
fn hidden_defence_follows_the_level_bands() {
    let bands = &DEFAULT_LEVEL_BANDS;
    for (level, hidden) in [
        (1, 0),
        (44, 0),
        (45, 45),
        (55, 55),
        (56, 112),
        (57, 114),
        (64, 128),
        (65, 325),
        (99, 495),
    ] {
        assert_eq!(Formula::band_value(bands, level), hidden, "level {level}");
    }
}

/// Research §4.4, "morale inside type B": N = 100, M = −10, ×0.7: (N + M) × 0.7 = 63, or N × 0.7 + M = 60.
#[test]
fn type_b_cuts_morale_too_or_not() {
    let inside = type_b::factor(type_b::bracket(100, -10, true), -30, FLOOR);
    assert_eq!(type_b::after(inside, -10, true), 63);
    let outside = type_b::factor(type_b::bracket(100, -10, false), -30, FLOOR);
    assert_eq!(type_b::after(outside, -10, false), 60);
}

/// The range penalty: ranged attacks at 1 cell or less (the calculator's answers, `evidence/combat/range/
/// calculator.toml`: 933 at 1 cell, none at 2).
#[test]
fn the_range_penalty_applies_to_close_ranged_attacks_only() {
    let penalty = RangePenalty::default();
    assert!(type_b::range_penalised(true, 1, &penalty, false));
    assert!(type_b::range_penalised(true, 0, &penalty, false));
    assert!(!type_b::range_penalised(true, 2, &penalty, false));
    assert!(!type_b::range_penalised(false, 1, &penalty, false));
    assert!(!type_b::range_penalised(true, 1, &penalty, true), "an effect lifts it");
}

/// The damage research's S7, the one measured official hit: base 336, fairy 80 %, 70 energy, against a neutral
/// monster (×1.3): F = ⌊436 × 0.8⌋ = 348, E = ⌊418 × 1.3⌋ = 543.
#[test]
fn element_damage_of_the_measured_hit() {
    let inputs = element::ElementInputs {
        base: 336,
        rate: 80,
        energies: 70,
        matches: true,
        advantage_pct: 130,
        ..element::ElementInputs::default()
    };
    let fairy = element::fairy(&inputs, Mismatch::EnergiesOnly);
    assert_eq!(fairy, 348);
    let e0 = element::before_advantage(&inputs, fairy, Mismatch::EnergiesOnly);
    assert_eq!(e0, 418);
    assert_eq!(element::advantage(e0, 130), 543);
}

/// Research Q-new-4: on a mismatch the fairy damage is 0 and the energies stay (default), everything goes, or
/// everything stays.
#[test]
fn a_skill_of_another_element_keeps_what_the_switch_says() {
    let inputs = element::ElementInputs {
        base: 336,
        rate: 80,
        energies: 70,
        matches: false,
        ..element::ElementInputs::default()
    };
    let parts = |mismatch| {
        let fairy = element::fairy(&inputs, mismatch);
        element::before_advantage(&inputs, fairy, mismatch)
    };
    assert_eq!(parts(Mismatch::EnergiesOnly), 70);
    assert_eq!(parts(Mismatch::Nothing), 0);
    assert_eq!(parts(Mismatch::Everything), 418);
}

/// V1 12:13: 100 % resistance or more leaves no element; a negative resistance amplifies.
#[test]
fn resistance_caps_at_100_and_amplifies_below_0() {
    assert_eq!(element::resisted(500, 100), 0);
    assert_eq!(element::resisted(500, 150), 0);
    assert_eq!(element::resisted(501, 50), 250);
    assert_eq!(element::resisted(500, -20), 600);
    let inputs = element::ElementInputs {
        element_pct: 10,
        taken_pct: -50,
        ..element::ElementInputs::default()
    };
    // 101 × 1.1 = 111.1 → 111; × 0.5 = 55.5 → 55.
    assert_eq!(element::finished(101, &inputs, FLOOR), 55);
}

/// The owner's R8: values of one kind add (50 + 10 → ×1.6), kinds multiply (×1.5 then ×1.1 → 1650).
#[test]
fn type_a_kinds_multiply_and_values_within_a_kind_add() {
    assert_eq!(type_a::kind(1000, 60, FLOOR), 1600);
    assert_eq!(type_a::kind(type_a::kind(1000, 50, FLOOR), 10, FLOOR), 1650);
    // Soft defence: at −100 % or less, 1 damage.
    assert_eq!(type_a::soft_defence(1000, -100, FLOOR), 1);
    assert_eq!(type_a::soft_defence(1000, -150, FLOOR), 1);
    assert_eq!(type_a::soft_defence(1001, -10, FLOOR), 900);
}

#[test]
fn the_finishing_stages() {
    // PvP: half, floored.
    assert_eq!(finish::pvp(75, 50), 37);
    // The low-damage rule: at or below 5.
    let low = LowDamage::default();
    assert!(finish::is_low(5, &low));
    assert!(finish::is_low(0, &low));
    assert!(!finish::is_low(6, &low));
    // A percent of the target's maximum HP: 10 % of 1,005.
    assert_eq!(finish::pct_max_hp(300, 1005, 10, PctMaxHp::Replace), 100);
    assert_eq!(finish::pct_max_hp(300, 1005, 10, PctMaxHp::Add), 400);
    assert_eq!(finish::capped(500, Some(300)), 300);
    assert_eq!(finish::capped(500, None), 500);
}

/// The hit chance: the reference server's curve, at least 40 % (research Q-new-1).
#[test]
fn the_hit_chance_follows_the_curve() {
    let constants = HitConstants::default();
    // Gap 0: 100/π × atan(2) + 50 = 85.24 %.
    assert_eq!(hit::hit_chance(100, 100, 50, 50, &constants).get(), 8524);
    // A large lead: close to 100 % (atan(152): 99.79 %).
    assert_eq!(hit::hit_chance(10_000, 0, 1, 1, &constants).get(), 9979);
    // A large gap the other way: the floor.
    assert_eq!(hit::hit_chance(0, 10_000, 1, 1, &constants).get(), 4000);
    // Morale counts 4 points per level: 10 levels up = 40 hit rate.
    assert_eq!(
        hit::hit_chance(100, 100, 60, 50, &constants),
        hit::hit_chance(140, 100, 50, 50, &constants)
    );
}

#[test]
fn the_arc_tangent_matches_the_library_closely() {
    for step in -400..=400 {
        let x = f64::from(step) / 20.0;
        assert!((hit::atan(x) - x.atan()).abs() < 1e-12, "atan({x})");
    }
}
