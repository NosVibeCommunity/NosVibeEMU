//! The pure rules: the combat lockout's boundary, the pockets, what may be listed, the net gold (research A4.8).

use game_api::items::{ItemInstance, Lines, SpecialistProgress};
use game_api::{Fight, GameTime};
use ids::{CharacterId, ItemInstanceId, ItemVnum, Pocket};
use system_trade::rules::{COMBAT_LOCKOUT_MS, GoldProblem, Unlistable, in_combat, listable, net_gold, tradable_pocket};

fn stack(amount: u16) -> ItemInstance {
    ItemInstance::new(ItemInstanceId::new(5), ItemVnum::new(1001), amount)
}

/// A hit taken or a skill used within 10 s locks; at exactly 10 s it no longer does.
#[test]
fn the_combat_lockout_lasts_ten_seconds() {
    let at = GameTime::from_millis(1_000);
    let hit = Fight {
        last_damage: Some(at),
        ..Fight::default()
    };
    let skill = Fight {
        last_skill: Some(at),
        ..Fight::default()
    };
    for fight in [&hit, &skill] {
        assert!(in_combat(fight, at.plus_millis(COMBAT_LOCKOUT_MS - 1)));
        assert!(!in_combat(fight, at.plus_millis(COMBAT_LOCKOUT_MS)));
    }
    assert!(!in_combat(&Fight::default(), at), "never fought");
}

/// Only the equipment, main and etc pockets trade.
#[test]
fn only_three_pockets_trade() {
    assert_eq!(tradable_pocket(0), Some(Pocket::Equipment));
    assert_eq!(tradable_pocket(1), Some(Pocket::Main));
    assert_eq!(tradable_pocket(2), Some(Pocket::Etc));
    for code in [3, 6, 7, 9, 255] {
        assert_eq!(tradable_pocket(code), None, "pocket {code}");
    }
}

/// Amounts from 1 to the stack; a part of an item with lines cannot be split; `cannot_trade`, an inert item, a bound
/// item and a destroyed card are refused.
#[test]
fn what_may_be_listed() {
    let item = stack(5);
    assert_eq!(listable(Some(&item), Some(false), 1), Ok(()));
    assert_eq!(listable(Some(&item), Some(false), 5), Ok(()));
    assert_eq!(listable(Some(&item), Some(false), 0), Err(Unlistable::Amount));
    assert_eq!(listable(Some(&item), Some(false), 6), Err(Unlistable::Amount));
    assert_eq!(listable(None, Some(false), 1), Err(Unlistable::NoItem));
    assert_eq!(listable(Some(&item), Some(true), 1), Err(Unlistable::NotTradable));
    assert_eq!(listable(Some(&item), None, 1), Err(Unlistable::NotTradable), "inert");

    let mut bound = stack(1);
    bound.bound = Some(CharacterId::new(3));
    assert_eq!(listable(Some(&bound), Some(false), 1), Err(Unlistable::NotTradable));

    let mut lined = stack(4);
    lined.lines = Some(Box::default());
    assert_eq!(listable(Some(&lined), Some(false), 4), Ok(()), "whole");
    assert_eq!(
        listable(Some(&lined), Some(false), 2),
        Err(Unlistable::Amount),
        "no split"
    );

    let mut card = stack(1);
    card.lines = Some(Box::new(Lines {
        specialist: Some(SpecialistProgress {
            destroyed: true,
            ..SpecialistProgress::NEW
        }),
        ..Lines::default()
    }));
    assert_eq!(listable(Some(&card), Some(false), 1), Err(Unlistable::NotTradable));
}

/// Net gold: what is carried, less what is given, plus what is received; an offer above what is carried is refused,
/// and so is an end above the limit, but not a trade whose gross sum is above it (the reference's defect).
#[test]
fn the_net_gold_of_a_side() {
    assert_eq!(net_gold(100, 40, 10, 1_000), Ok(70));
    assert_eq!(net_gold(100, 101, 0, 1_000), Err(GoldProblem::NotEnough));
    assert_eq!(net_gold(900, 0, 101, 1_000), Err(GoldProblem::AboveLimit));
    assert_eq!(net_gold(900, 0, 100, 1_000), Ok(1_000), "the limit itself");
    // 1 000 carried + 500 received is above the limit gross, but the side gives 600: it ends at 900.
    assert_eq!(net_gold(1_000, 600, 500, 1_000), Ok(900));
    assert_eq!(
        net_gold(u64::MAX, 0, 1, u64::MAX),
        Err(GoldProblem::AboveLimit),
        "no overflow"
    );
}
