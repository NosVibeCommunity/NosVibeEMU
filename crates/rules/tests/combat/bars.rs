//! A transformed player's bar (D115; `docs/spec/specialists/skills.md` §5): `by.rage` holds for a transformed player
//! and scales its value by the bar's points; the other bars' conditions do not hold yet; no bar, no rage.

use effects::{Bucket, Condition};
use rules::combat::{Range, Side, holds, scale};

use super::support::{bucket_effect, context, melee, monster, player};

/// Source: reference server, "attack increased by the rage bar" (60.41: the bar's points × the value).
#[test]
fn the_rage_condition_reads_a_transformed_players_bar() {
    let rage = bucket_effect(Bucket::TotalCommon, 3, Condition::ByRage);
    let heat = bucket_effect(Bucket::TotalCommon, 3, Condition::ByHeat);
    let mut attacker = player(50, 100, Range { min: 10, max: 10 }, 0);
    let untransformed = context(attacker, monster(50, 0), melee());
    assert!(!holds(&rage, Side::Attacker, &untransformed), "no bar: untransformed");
    attacker.bar = Some(7);
    let ctx = context(attacker, monster(50, 0), melee());
    assert!(holds(&rage, Side::Attacker, &ctx));
    assert_eq!(scale(&rage, Side::Attacker, &ctx), 7);
    assert!(!holds(&heat, Side::Attacker, &ctx), "heat waits for its card's rule");
    assert!(!holds(&rage, Side::Target, &ctx), "the monster has no bar");
    attacker.bar = Some(0);
    let empty = context(attacker, monster(50, 0), melee());
    assert_eq!(scale(&rage, Side::Attacker, &empty), 0, "an empty bar adds nothing");
}
