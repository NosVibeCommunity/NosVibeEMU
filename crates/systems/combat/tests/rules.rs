//! The rules of the combat system that need no world: the base skills of `ski` and the open world's revival.

use content::{CellPos, Place, Revive, SavePoint};
use ids::{Class, ItemVnum, MapId};
use system_combat::death::{Deadlines, OpenWorld, Revival, RevivePolicy};
use system_combat::skills::base_skills;

/// Source: reference server, the skill list generator (`200 + 20 × class`, `201 + 20 × class`; 1525 and 1529).
#[test]
fn each_class_names_its_base_skills() {
    assert_eq!(base_skills(Class::Adventurer), (200, 201));
    assert_eq!(base_skills(Class::Swordsman), (220, 221));
    assert_eq!(base_skills(Class::Archer), (240, 241));
    assert_eq!(base_skills(Class::Mage), (260, 261));
    assert_eq!(base_skills(Class::MartialArtist), (1525, 1529));
}

/// The reference server's numbers: the dialog after 2 s, the forced revival after 30 s, free up to level 20, else 10
/// Seeds of Power (item 1012) for half the maxima.
const RULES: Revive = Revive {
    dialog_delay_ms: 2_000,
    forced_delay_ms: 30_000,
    free_up_to_level: 20,
    item: 1012,
    item_amount: 10,
    paid_percent: 50,
};

fn save(ask: bool, percent: u8) -> SavePoint {
    SavePoint {
        place: Place {
            map: MapId::new(1),
            cell: CellPos::new(12, 6),
        },
        radius: 1,
        ask,
        percent,
    }
}

#[test]
fn a_map_with_the_dialog_asks_then_forces() {
    assert_eq!(
        OpenWorld.deadlines(&RULES, &save(true, 0)),
        Deadlines {
            dialog_ms: Some(2_000),
            forced_ms: 30_000
        }
    );
    assert_eq!(
        OpenWorld.forced(&RULES, &save(true, 0)),
        Revival::SavePoint { percent: 0 }
    );
}

/// A map whose dead revive without a dialog (the reference server's NosVille): at the save point when the dialog
/// would have come, with the save point's share.
#[test]
fn a_map_without_the_dialog_forces_at_once() {
    assert_eq!(
        OpenWorld.deadlines(&RULES, &save(false, 50)),
        Deadlines {
            dialog_ms: None,
            forced_ms: 2_000
        }
    );
    assert_eq!(
        OpenWorld.forced(&RULES, &save(false, 50)),
        Revival::SavePoint { percent: 50 }
    );
}

#[test]
fn reviving_in_place_is_free_up_to_the_level_then_costs_the_item() {
    let point = save(true, 0);
    assert_eq!(
        OpenWorld.answer(&RULES, &point, 20, true),
        Revival::InPlace {
            percent: 100,
            cost: None
        }
    );
    assert_eq!(
        OpenWorld.answer(&RULES, &point, 21, true),
        Revival::InPlace {
            percent: 50,
            cost: Some((ItemVnum::new(1012), 10))
        }
    );
    assert_eq!(
        OpenWorld.answer(&RULES, &point, 21, false),
        Revival::SavePoint { percent: 0 }
    );
    assert_eq!(
        OpenWorld.dialog(&RULES, 20),
        "Do you want to revive? It will be free until level 20."
    );
    assert_eq!(
        OpenWorld.dialog(&RULES, 21),
        "Do you want to revive? It will cost you 10 Seeds of Power"
    );
}

/// D123: a ranked partner skill's amounts are scaled (rounded down), its chances are not.
///
/// Source: reference server, a partner skill's BCards scaled by its rank.
#[test]
fn a_ranked_skill_scales_its_amounts_only() {
    use content::Decimal;
    use effects::{Activation, Arg, Args, Bucket, EffectKind, Op, Origin, Stacking, Value, Verification};
    let effect = effects::Effect {
        what: EffectKind::Damage {
            bucket: Bucket::TotalCommon,
            op: Op::Add,
            value: Value::Flat(15),
        },
        when: Activation::Passive,
        condition: effects::Condition::None,
        stacking: Stacking::Sum,
        status: Verification::Assumed,
        args: Args {
            first: Arg::Amount(Value::PerLevel(-7)),
            second: Arg::Chance(Value::Flat(40)),
        },
        origin: Origin::Shell {
            option: effects::ShellOption::DamagePct,
            value: 15,
        },
    };
    let scaled = system_combat::hit::scaled(effect, Decimal::from_ten_thousandths(15_000));
    let EffectKind::Damage { value, .. } = scaled.what else {
        panic!("a damage effect");
    };
    assert_eq!(value, Value::Flat(22));
    assert_eq!(scaled.args.first, Arg::Amount(Value::PerLevel(-11)));
    assert_eq!(scaled.args.second, Arg::Chance(Value::Flat(40)));
}
