//! The character window (`docs/spec/stats/sheet.md` §5): HP, MP and speed from their bases, percents and flat values,
//! and what changed between two windows.

use crate::stats::support::{TestGear, Worn, items, sheet, sheet_on, with};
use ids::{Class, EquipSlot};
use rules::stats::window;

/// Reference server (maximum HP and MP): the base times (1 + the percent), floored, then the flat values; speed:
/// (base + flat) times (1 + the percent), at most 59.
#[test]
fn hp_mp_and_speed_take_percents_on_their_base_and_flat_values_after() {
    let entries = [(
        2000,
        "ring",
        r#"{ bcard = "32.4", first = 10 }, { bcard = "33.1", first = 50 }, { bcard = "32.5", first = 15 }, { bcard = "19.4", first = 6 }, { bcard = "19.2", first = 50 }"#,
    )];
    let content = with(&[("items/02.toml", &items(&entries))]);
    let gear = TestGear::wearing([Worn::new(EquipSlot::Ring, 2000)]);
    let w = window(&sheet_on(&content, Class::Archer, 1, &gear));
    // HP: ⌊221 × 1.10⌋ + 50; MP: ⌊60 × 1.15⌋; speed: (15 + 6) × 1.5 = 31.
    assert_eq!((w.hp_max, w.mp_max, w.speed), (293, 69, 31));
    let fast = [(
        2001,
        "ring",
        r#"{ bcard = "19.4", first = 40 }, { bcard = "19.2", first = 100 }"#,
    )];
    let content = with(&[("items/02.toml", &items(&fast))]);
    let gear = TestGear::wearing([Worn::new(EquipSlot::Ring, 2001)]);
    assert_eq!(window(&sheet_on(&content, Class::Archer, 1, &gear)).speed, 59);
}

/// The stats system sends a packet only for the part of the window that changed.
#[test]
fn a_window_tells_which_packets_changed() {
    let bare = window(&sheet(Class::Swordsman, 1, &TestGear::default()));
    let armed = window(&sheet(
        Class::Swordsman,
        1,
        &TestGear::wearing([Worn::new(EquipSlot::MainWeapon, 1)]),
    ));
    assert!(armed.sc_differs(&bare));
    assert!(!armed.maxima_differ(&bare));
    assert!(!armed.speed_differs(&bare));
    let higher = window(&sheet(Class::Swordsman, 2, &TestGear::default()));
    assert!(higher.maxima_differ(&bare) && higher.sc_differs(&bare));
    assert!(!bare.sc_differs(&bare));
}
