//! A partner's equipment in play (`docs/spec/items/equipment.md` §6, `docs/spec/companions/stats.md`): `wear` and
//! `remove` with its number move the item, its sheet takes it, and its owner gets the window, gauges and `cond`.

use crate::support::{PET, TOWN, companion, enter, hero_with, mate_of, send, with, world};
use game_api::CompanionRef;
use game_api::items::{ItemInstance, ItemPlace};
use ids::{ItemInstanceId, ItemVnum, PartnerPart, Pocket};

/// A melee partner (monster 1) of level 5 in the team, and in the equipment pocket the partner weapon (slot 0) and a
/// player's sword (slot 1).
fn dressed() -> (testkit::sim::Simulator, testkit::sim::SessionId, u32) {
    let mut sim = crate::support::game();
    let item = |n: u64, vnum: u32| ItemInstance::new(ItemInstanceId::new(n), ItemVnum::new(vnum), 1);
    let items = vec![
        (ItemPlace::Pocket(Pocket::Equipment, 0), item(1, 1080)),
        (ItemPlace::Pocket(Pocket::Equipment, 1), item(2, 1)),
    ];
    let partner = companion(CompanionRef::partner(0), PET, 5, true);
    let (session, _) = enter(&mut sim, hero_with(1, TOWN, (5, 5), vec![partner], items));
    let (id, _) = mate_of(&sim, 0, 1, CompanionRef::partner(0)).expect("the partner stands");
    (sim, session, id)
}

#[test]
fn a_partner_wears_its_weapon_and_its_sheet_and_window_show_it() {
    let (mut sim, session, id) = dressed();
    let mate = |sim: &testkit::sim::Simulator| {
        let w = world(sim, 0);
        let key = w.player_by_character(ids::CharacterId::new(1)).unwrap();
        let record = w
            .player(key)
            .unwrap()
            .companions()
            .unwrap()
            .get(CompanionRef::partner(0))
            .unwrap();
        *w.mate_sheet(record.mate().unwrap()).unwrap().main()
    };
    let before = mate(&sim);
    let lines = send(&mut sim, session, &["wear 0 1"]);
    let after = mate(&sim);
    assert_eq!(after.weapon.map(|w| w.vnum), Some(ItemVnum::new(1080)));
    // The partner weapon's 8 to 12 on top of the partner's own.
    assert_eq!((after.min - before.min, after.max - before.max), (8, 12));
    let window = with(&lines, "sc_n ");
    assert_eq!(window.len(), 1, "{lines:?}");
    assert!(window[0].contains(" 1080.0.0 "), "{}", window[0]);
    assert_eq!(with(&lines, &format!("cond 2 {id} ")).len(), 1, "{lines:?}");
    assert_eq!(with(&lines, &format!("pst 2 {id} ")).len(), 1, "{lines:?}");
    assert!(world(&sim, 0).players().any(|(_, p)| {
        p.items()
            .get(ItemPlace::Partner {
                mate: 0,
                part: PartnerPart::Weapon,
            })
            .is_some()
    }));

    let lines = send(&mut sim, session, &["remove 0 1"]);
    assert_eq!(mate(&sim).min, before.min);
    assert_eq!(with(&lines, "sc_n ").len(), 1);
    assert!(with(&lines, "ivn 0 0.1080").len() == 1, "{lines:?}");
}

#[test]
fn a_player_weapon_is_refused_with_the_partner_message() {
    let (mut sim, session, _) = dressed();
    let lines = send(&mut sim, session, &["wear 1 1"]);
    assert!(
        lines
            .iter()
            .any(|line| line.ends_with("Your partner can't wear this item.")),
        "{lines:?}"
    );
    assert!(with(&lines, "sc_n ").is_empty());
}
