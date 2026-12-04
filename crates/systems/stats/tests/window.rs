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

/// Y7: the current HP and MP are cut to the maxima once the client was shown a window: the stored values stand at the
/// world entry's join (as the reference server's first seconds), the next rebuild cuts them.
#[test]
fn current_hp_and_mp_above_the_maxima_are_cut_at_the_next_rebuild() {
    let mut record = hero(1, 10, vec![(ItemPlace::Worn(EquipSlot::Ring), item(1, 30))]);
    record.hp = 100_000;
    record.mp = 100_000;
    let (mut sim, sessions) = entered(vec![record]);
    operator(&mut sim, "item.cellon", "slot=ring option=0 value=90 player=Hero1").unwrap();
    let lines = sim.received(sessions[0]).unwrap();
    let stat = headed(&lines, "stat");
    assert_eq!(stat.len(), 1, "{lines:#?}");
    let values: Vec<u32> = stat[0].split(' ').skip(1).take(4).map(|v| v.parse().unwrap()).collect();
    assert_eq!(
        (values[0], values[2]),
        (values[1], values[3]),
        "cut to the maxima: {}",
        stat[0]
    );
    assert!(values[1] < 100_000);
}

/// PR #12 P1: a rebuild that cuts the current HP or MP sends `stat` even when no maximum changed, so the client shows
/// the cut values (a new adventurer enters with MP 221 above its 60; taking off the ring changes only `sc`).
#[test]
fn a_cut_of_the_current_values_sends_stat_without_a_change_of_the_maxima() {
    let mut record = hero(1, 10, vec![(ItemPlace::Worn(EquipSlot::Ring), item(1, 30))]);
    record.mp = 100_000;
    let (mut sim, sessions) = entered(vec![record]);
    sim.send(sessions[0], &["remove 7 0"]).unwrap();
    let lines = sim.received(sessions[0]).unwrap();
    let stat = headed(&lines, "stat");
    assert_eq!(stat.len(), 1, "{lines:#?}");
    let values: Vec<u32> = stat[0].split(' ').skip(1).take(4).map(|v| v.parse().unwrap()).collect();
    assert_eq!(values[2], values[3], "MP cut to its maximum: {}", stat[0]);
    assert_eq!(headed(&lines, "sc").len(), 1, "{lines:#?}");
    // Nothing more to cut: the next rebuild that changes only `sc` sends no `stat`.
    sim.send(sessions[0], &["wear 0 0 1"]).unwrap();
    let lines = sim.received(sessions[0]).unwrap();
    assert_eq!(headed(&lines, "sc").len(), 1, "{lines:#?}");
    assert!(headed(&lines, "stat").is_empty(), "{lines:#?}");
}
