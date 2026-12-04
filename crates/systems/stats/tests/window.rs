//! The character window after a rebuild (`api.md` §2): only the packets whose part changed are sent.

use crate::support::{entered, headed, hero, item, operator};
use game_api::items::ItemPlace;
use ids::{EquipSlot, Pocket};

#[test]
fn a_hp_cellon_line_on_a_worn_ring_sends_stat_and_no_sc() {
    let (mut sim, sessions) = entered(vec![hero(1, 10, vec![(ItemPlace::Worn(EquipSlot::Ring), item(1, 30))])]);
    operator(&mut sim, "item.cellon", "slot=ring option=0 value=90 player=Hero1").unwrap();
    let lines = sim.received(sessions[0]).unwrap();
    let stat = headed(&lines, "stat");
    assert_eq!(stat.len(), 1, "{lines:#?}");
    let maxima: Vec<&str> = stat[0].split(' ').collect();
    assert!(maxima[2].parse::<u32>().unwrap() >= 90, "{}", stat[0]);
    assert!(headed(&lines, "sc").is_empty(), "{lines:#?}");
    assert!(headed(&lines, "cond").is_empty(), "{lines:#?}");
}

#[test]
fn a_change_to_a_pocket_item_sends_no_window() {
    let (mut sim, sessions) = entered(vec![hero(
        1,
        10,
        vec![(ItemPlace::Pocket(Pocket::Equipment, 4), item(1, 30))],
    )]);
    operator(&mut sim, "item.cellon", "slot=4 option=0 value=90 player=Hero1").unwrap();
    let lines = sim.received(sessions[0]).unwrap();
    for header in ["stat", "cond", "sc"] {
        assert!(headed(&lines, header).is_empty(), "{lines:#?}");
    }
}

#[test]
fn a_rebuild_reaches_only_its_player() {
    let (mut sim, sessions) = entered(vec![
        hero(1, 10, vec![(ItemPlace::Worn(EquipSlot::Ring), item(1, 30))]),
        hero(2, 10, vec![(ItemPlace::Worn(EquipSlot::Ring), item(2, 30))]),
    ]);
    operator(&mut sim, "item.cellon", "slot=ring option=0 value=90 player=Hero1").unwrap();
    assert_eq!(headed(&sim.received(sessions[0]).unwrap(), "stat").len(), 1);
    let other = sim.received(sessions[1]).unwrap();
    assert!(headed(&other, "stat").is_empty(), "{other:#?}");
}

#[test]
fn taking_off_the_ring_sends_sc_for_its_attack() {
    // The synthetic ring adds 5 attack (3.1): `sc` changes, the maxima do not.
    let (mut sim, sessions) = entered(vec![hero(1, 10, vec![(ItemPlace::Worn(EquipSlot::Ring), item(1, 30))])]);
    sim.send(sessions[0], &["remove 7 0"]).unwrap();
    let lines = sim.received(sessions[0]).unwrap();
    assert_eq!(headed(&lines, "sc").len(), 1, "{lines:#?}");
    assert!(headed(&lines, "stat").is_empty(), "{lines:#?}");
}
