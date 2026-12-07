//! `u_i` (D134, `docs/spec/items/use.md`): wearing a card or a costume from its pocket, a recovery potion, an item
//! without a use.

use crate::support::{content, entered, exchange, hero, item, items_of, vnum};
use game_api::items::ItemPlace;
use ids::{Class, EquipSlot, Pocket};
use testkit::sim::{SimConfig, Simulator};

fn main(slot: u8) -> ItemPlace {
    ItemPlace::Pocket(Pocket::Main, slot)
}

#[test]
fn a_potion_heals_spends_one_and_waits_before_the_next() {
    let mut record = hero(1, vec![(main(0), item(1, vnum::POTION, 3))]);
    record.hp = 100;
    let (mut sim, session) = entered(record);
    let lines = exchange(&mut sim, session, "u_i 1 1 1 0");
    assert!(lines.contains(&"ivn 1 0.1001.2.0".to_owned()), "{lines:#?}");
    assert!(lines.iter().any(|l| l.starts_with("stat 150 ")), "{lines:#?}");
    // Within 500 ms: nothing.
    assert!(exchange(&mut sim, session, "u_i 1 1 1 0").is_empty());
    sim.advance(500).unwrap();
    sim.received(session).unwrap();
    let lines = exchange(&mut sim, session, "u_i 1 1 1 0");
    assert!(lines.contains(&"ivn 1 0.1001.1.0".to_owned()), "{lines:#?}");
}

#[test]
fn a_potion_at_full_hp_and_mp_is_kept() {
    let (mut sim, session) = entered(hero(1, vec![(main(0), item(1, vnum::POTION, 1))]));
    assert!(exchange(&mut sim, session, "u_i 1 1 1 0").is_empty());
    assert_eq!(items_of(&sim, 1), [(main(0), vnum::POTION, 1)]);
}

/// A full potion (`world.toml` `[[full_potion]]`, synthetic 1249: both pools) fills HP and MP to their maxima; a
/// potion restoring nothing (1250) is never spent (council P7A N8).
#[test]
fn a_full_potion_fills_both_pools_and_an_empty_one_is_kept() {
    let mut record = hero(
        1,
        vec![
            (main(0), item(1, ids::ItemVnum::new(1249), 1)),
            (main(1), item(2, ids::ItemVnum::new(1250), 1)),
        ],
    );
    record.hp = 10;
    record.mp = 1;
    let (mut sim, session) = entered(record);
    let lines = exchange(&mut sim, session, "u_i 1 1 1 1");
    assert_eq!(lines, ["say 1 1 10 You can't use this item."]);
    assert_eq!(items_of(&sim, 1).len(), 2, "kept");
    let lines = exchange(&mut sim, session, "u_i 1 1 1 0");
    assert!(lines.contains(&"ivn 1 0.0.0.0.0".to_owned()), "{lines:#?}");
    let p = sim.shard(0).unwrap().world().players().next().unwrap().1;
    let vitals = p.stats.sheet.vitals();
    assert_eq!(
        (i64::from(p.hp), i64::from(p.mp)),
        (vitals.hp_max.into(), vitals.mp_max.into())
    );
}

/// A potion that heals only the pool that is full is kept: an HP potion when only MP is missing, an MP potion when
/// only HP is (potion 1001 rewritten by a reload; PR #18 F4).
#[test]
fn a_potion_for_the_full_pool_only_is_kept() {
    for (heal, hp, mp) in [("heal = { hp = 50 }", 221, 1), ("heal = { mp = 20 }", 10, 60)] {
        let mut record = hero(1, vec![(main(0), item(1, vnum::POTION, 1))]);
        (record.hp, record.mp) = (hp, mp);
        let (mut sim, session) = entered(record);
        let base = content();
        let path = "items/01.toml";
        let text = String::from_utf8(base.source().file(path).unwrap().to_vec()).unwrap();
        let mut changes = content::ChangeSet::new();
        changes.write(path, text.replacen("heal = { hp = 50, mp = 20 }", heal, 1).into_bytes());
        let (content, diff, _) = content::prepare(&base, changes).expect("valid").into_parts();
        sim.commit_content(std::sync::Arc::new(content), std::sync::Arc::new(diff))
            .unwrap();
        sim.received(session).unwrap();
        assert!(exchange(&mut sim, session, "u_i 1 1 1 0").is_empty(), "{heal}");
        assert_eq!(items_of(&sim, 1), [(main(0), vnum::POTION, 1)], "{heal}");
    }
}

#[test]
fn the_last_potion_leaves_the_slot_with_a_destroyed_event() {
    let mut record = hero(1, vec![(main(3), item(1, vnum::POTION, 1))]);
    record.hp = 10;
    let (mut sim, session) = entered(record);
    let lines = exchange(&mut sim, session, "u_i 1 1 1 3");
    assert!(lines.contains(&"ivn 1 3.0.0.0.0".to_owned()), "{lines:#?}");
    assert!(items_of(&sim, 1).is_empty());
}

#[test]
fn an_item_without_a_use_does_nothing() {
    let items = vec![(ItemPlace::Pocket(Pocket::Etc, 0), item(1, vnum::PEBBLE, 5))];
    let (mut sim, session) = entered(hero(1, items));
    assert!(exchange(&mut sim, session, "u_i 1 1 2 0").is_empty());
    assert!(exchange(&mut sim, session, "u_i 1 1 9 0").is_empty());
    assert!(exchange(&mut sim, session, "u_i 1 1 1 5").is_empty());
}

#[test]
fn a_card_is_worn_from_the_specialist_pocket() {
    let mut record = hero(
        1,
        vec![(ItemPlace::Pocket(Pocket::Specialist, 2), item(1, vnum::CARD, 1))],
    );
    record.class = Class::Swordsman;
    record.level = 30;
    record.job_level = 20;
    let mut sim = Simulator::with_game(content(), SimConfig::default()).unwrap();
    sim.store_mut().insert(record);
    let session = sim.enter(crate::support::login(1)).unwrap();
    sim.received(session).unwrap();
    let lines = exchange(&mut sim, session, "u_i 1 1 6 2");
    assert!(lines.iter().any(|l| l.starts_with("equip ")), "{lines:#?}");
    assert_eq!(
        items_of(&sim, 1),
        [(ItemPlace::Worn(EquipSlot::Specialist), vnum::CARD, 1)]
    );
}

#[test]
fn a_timed_costume_asks_to_bind_with_a_u_i_answer_then_is_worn_from_the_costume_pocket() {
    let place = ItemPlace::Pocket(Pocket::Costume, 1);
    let (mut sim, session) = entered(hero(1, vec![(place, item(1, vnum::SUIT, 1))]));
    let lines = exchange(&mut sim, session, "u_i 1 1 7 1");
    assert!(lines.iter().any(|l| l.starts_with("qna #u_i^1^1^7^1^1 ")), "{lines:#?}");
    let lines = exchange(&mut sim, session, "u_i 1 1 7 1 1");
    assert!(lines.iter().any(|l| l.starts_with("equip ")), "{lines:#?}");
    assert_eq!(
        items_of(&sim, 1),
        [(ItemPlace::Worn(EquipSlot::CostumeSuit), vnum::SUIT, 1)]
    );
}

/// Source: reference servers, the potion handler (the family's potion value added to what a potion restores; research
/// 2 §1.7): the percent of the amount, rounded down.
#[test]
fn the_family_potion_upgrade_adds_its_percent() {
    use system_inventory::usage::with_family_bonus;
    assert_eq!(with_family_bonus(100, 0), 100);
    assert_eq!(with_family_bonus(100, 5), 105);
    assert_eq!(with_family_bonus(30, 15), 34);
    assert_eq!(with_family_bonus(0, 15), 0);
    assert_eq!(with_family_bonus(u16::MAX, 100), 131_070);
}
