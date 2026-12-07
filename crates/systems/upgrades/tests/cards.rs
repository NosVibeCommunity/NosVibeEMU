//! The specialist card upgrade, the free scroll, the sigil and perfection (task 7.7,
//! `docs/spec/upgrades/specialists.md`) on the synthetic tables (`specialists.toml`): card 50 (group "first": souls
//! 1235, stone 1237), card 1051 (same group, not the free scroll's), steps +0, +1, +2 (level 10), +14 and +19 (the
//! limited scroll 1248 first), the scroll 1236, the free scroll 1241 (`up_gr 35`, card 50), the sigil 1238 (below
//! +15), perfection 0–9 (500 gold, 1 stone, 1 point) and 10–99 (1000 gold, 2 stones, 1–2 points).

use super::*;
use game_api::items::{Perfection, SpecialistProgress};

const CARD: ItemPlace = ItemPlace::Pocket(Pocket::Specialist, 0);
const OTHER: ItemPlace = ItemPlace::Pocket(Pocket::Specialist, 1);
const ETC: fn(u8) -> ItemPlace = |slot| ItemPlace::Pocket(Pocket::Etc, slot);
const MAIN: fn(u8) -> ItemPlace = |slot| ItemPlace::Pocket(Pocket::Main, slot);

/// Card `vnum` at `upgrade`, of card level `level`, with `perfection`.
fn card(id: u64, vnum: u32, upgrade: u8, level: u8, perfection: Perfection) -> ItemInstance {
    let mut card = item(id, vnum, 1);
    card.upgrade = upgrade;
    card.set_specialist(SpecialistProgress {
        level,
        perfection,
        ..SpecialistProgress::NEW
    });
    card
}

/// The card materials: feathers 1233 and moons 1234 (etc 4, 5), souls 1235 (etc 6), stones 1237 (etc 7), the scroll
/// 1236 ×3 (main 5), the free scroll 1241 ×2 (main 6), the sigil 1238 ×2 (main 7), the limited scroll 1248 (main 8).
fn card_items(cards: Vec<(ItemPlace, ItemInstance)>) -> Vec<(ItemPlace, ItemInstance)> {
    let mut items = cards;
    items.extend([
        (ETC(4), item(920, 1233, 99)),
        (ETC(5), item(921, 1234, 99)),
        (ETC(6), item(922, 1235, 99)),
        (ETC(7), item(923, 1237, 20)),
        (MAIN(5), item(924, 1236, 3)),
        (MAIN(6), item(925, 1241, 2)),
        (MAIN(7), item(926, 1238, 2)),
        (MAIN(8), item(927, 1248, 1)),
    ]);
    items
}

fn amount(sim: &Simulator, place: ItemPlace) -> u16 {
    at(sim, place).map_or(0, |item| item.amount)
}

fn progress(sim: &Simulator, place: ItemPlace) -> SpecialistProgress {
    at(sim, place).expect("the card").specialist()
}

fn upgrade(sim: &Simulator, place: ItemPlace) -> u8 {
    at(sim, place).expect("the card").upgrade
}

fn gold(sim: &Simulator) -> u64 {
    me(sim).progress().gold()
}

#[test]
fn a_success_raises_the_card_and_spends_gold_materials_and_its_groups_souls() {
    let (mut sim, session) = entered(10_000, card_items(vec![(CARD, card(1, 50, 0, 1, Perfection::NONE))]));
    open(&mut sim, session, "n_run 12 9 2 1");
    force(&mut sim, &["success"]);
    let lines = exchange(&mut sim, session, "up_gr 9 6 0");
    assert!(has(&lines, "gold 8000 0"), "{lines:?}");
    assert!(has(&lines, "eff 1 1 3005"), "{lines:?}");
    assert!(has(&lines, "msg 0 Specialist Card upgraded successfully!"), "{lines:?}");
    assert!(has(&lines, "shop_end 1"), "{lines:?}");
    assert_eq!(upgrade(&sim, CARD), 1);
    assert_eq!([4, 5, 6].map(|slot| amount(&sim, ETC(slot))), [98, 98, 98]);
    assert!(!me(&sim).is_holding(), "released: the save is stored");
    audit_clean(&sim);
}

/// D138: an unprotected destruction keeps the card in its pocket, destroyed (not the reference's rarity −2); it is
/// refused by every later attempt with nothing spent.
#[test]
fn a_destruction_keeps_the_card_destroyed_and_every_attempt_refuses_it() {
    let (mut sim, session) = entered(10_000, card_items(vec![(CARD, card(1, 50, 0, 1, Perfection::NONE))]));
    open(&mut sim, session, "n_run 12 9 2 1");
    force(&mut sim, &["destroy"]);
    let lines = exchange(&mut sim, session, "up_gr 9 6 0");
    assert!(
        has(&lines, "msg 0 Specialist Card soul has been destroyed!"),
        "{lines:?}"
    );
    assert!(
        has(&lines, "ivn 6 0.50.-2.0.0"),
        "the card stays, its rarity −2 (U12): {lines:?}"
    );
    let card = at(&sim, CARD).expect("kept in its pocket");
    assert!(card.specialist().destroyed);
    assert_eq!(card.rarity.get(), 0, "not the reference's rarity −2");
    assert_eq!(amount(&sim, ETC(6)), 98, "the souls spent");

    let lines = exchange(&mut sim, session, "up_gr 9 6 0");
    assert!(
        has(&lines, "msg 0 You can't upgrade Specialist Card with a dead soul!"),
        "{lines:?}"
    );
    assert_eq!(gold(&sim), 8000, "nothing spent");
    open(&mut sim, session, "n_run 12 41 2 1");
    let lines = exchange(&mut sim, session, "up_gr 41 6 0");
    assert!(
        has(&lines, "msg 0 You can't upgrade Specialist Card with a dead soul!"),
        "{lines:?}"
    );
    assert_eq!(amount(&sim, ETC(7)), 20, "no stone spent");
    audit_clean(&sim);
}

/// The protected attempt (`up_gr 25`): a destruction keeps the card and the souls; a failure keeps the souls; a success
/// spends them. The scroll is spent every time; `shop_end 2`.
#[test]
fn a_scroll_keeps_the_card_and_its_souls_unless_it_succeeds() {
    let (mut sim, session) = entered(20_000, card_items(vec![(CARD, card(1, 50, 0, 1, Perfection::NONE))]));
    open(&mut sim, session, "n_run 12 9 2 1");
    force(&mut sim, &["destroy"]);
    let lines = exchange(&mut sim, session, "up_gr 25 6 0");
    assert!(has(&lines, "eff 1 1 3004"), "{lines:?}");
    assert!(
        has(&lines, "msg 0 Specialist Card upgrading failed but item was saved."),
        "{lines:?}"
    );
    assert!(has(&lines, "shop_end 2"), "{lines:?}");
    assert!(!progress(&sim, CARD).destroyed);
    assert_eq!(amount(&sim, ETC(6)), 99, "the souls kept");
    assert_eq!(amount(&sim, MAIN(5)), 2, "the scroll spent");

    force(&mut sim, &["fail"]);
    let lines = exchange(&mut sim, session, "up_gr 25 6 0");
    assert!(has(&lines, "msg 0 SP upgrading failed!"), "{lines:?}");
    assert_eq!(amount(&sim, ETC(6)), 99, "the souls kept");

    force(&mut sim, &["success"]);
    exchange(&mut sim, session, "up_gr 25 6 0");
    assert_eq!(upgrade(&sim, CARD), 1);
    assert_eq!(amount(&sim, ETC(6)), 98, "a success spends them");
    assert_eq!(amount(&sim, MAIN(5)), 0, "three scrolls spent");
    audit_clean(&sim);
}

/// The step's scrolls are tried in order, the limited copy first; a success from +15 is shouted to the shard.
#[test]
fn the_limited_scroll_goes_first_and_plus_15_is_shouted() {
    let (mut sim, session) = entered(10_000, card_items(vec![(CARD, card(1, 50, 14, 10, Perfection::NONE))]));
    open(&mut sim, session, "n_run 12 9 2 1");
    force(&mut sim, &["success"]);
    let lines = exchange(&mut sim, session, "up_gr 26 6 0");
    assert_eq!(upgrade(&sim, CARD), 15);
    assert_eq!(
        (amount(&sim, MAIN(8)), amount(&sim, MAIN(5))),
        (0, 3),
        "the limited copy spent"
    );
    assert!(
        lines
            .iter()
            .any(|line| line.starts_with("msg 5 Congratulations! Smith has upgraded their ") && line.ends_with("+15!")),
        "{lines:?}"
    );
    audit_clean(&sim);
}

#[test]
fn a_card_below_the_steps_level_or_without_a_step_is_refused_before_anything_is_spent() {
    let cards = vec![
        (CARD, card(1, 50, 2, 9, Perfection::NONE)),
        (OTHER, card(2, 50, 20, 10, Perfection::NONE)),
    ];
    let (mut sim, session) = entered(10_000, card_items(cards));
    open(&mut sim, session, "n_run 12 9 2 1");
    let lines = exchange(&mut sim, session, "up_gr 9 6 0");
    assert!(
        has(&lines, "msg 0 Specialist must have at least level 10 to upgrade!"),
        "{lines:?}"
    );
    let lines = exchange(&mut sim, session, "up_gr 9 6 1");
    assert!(has(&lines, "guri 6 1 1 0"), "+20: no step: {lines:?}");
    assert_eq!(gold(&sim), 10_000);
    assert_eq!(amount(&sim, ETC(4)), 99);
    // The equipment window does not open the card upgrade.
    open(&mut sim, session, "n_run 2 0 2 1");
    let lines = exchange(&mut sim, session, "up_gr 9 6 1");
    assert!(has(&lines, "guri 6 1 1 0"), "{lines:?}");
    assert!(!me(&sim).is_holding(), "nothing to save");
}

/// The free scroll opens its own window and upgrades only its own cards, spending the scroll alone (not the
/// reference's souls of every card); protected.
#[test]
fn the_free_scroll_upgrades_only_its_cards_and_spends_only_itself() {
    let cards = vec![
        (CARD, card(1, 50, 0, 1, Perfection::NONE)),
        (OTHER, card(2, 1051, 0, 1, Perfection::NONE)),
    ];
    let (mut sim, session) = entered(10_000, card_items(cards));
    let lines = exchange(&mut sim, session, "up_gr 35 6 0");
    assert!(has(&lines, "guri 6 1 1 0"), "no window yet: {lines:?}");
    let lines = exchange(&mut sim, session, "u_i 1 1 1 6");
    assert!(has(&lines, "wopen 35 0"), "{lines:?}");
    let lines = exchange(&mut sim, session, "up_gr 35 6 1");
    assert!(has(&lines, "guri 6 1 1 0"), "not its card: {lines:?}");
    assert_eq!(amount(&sim, MAIN(6)), 2);

    force(&mut sim, &["destroy"]);
    let lines = exchange(&mut sim, session, "up_gr 35 6 0");
    assert!(has(&lines, "shop_end 2"), "{lines:?}");
    assert!(!progress(&sim, CARD).destroyed, "protected");
    force(&mut sim, &["success"]);
    exchange(&mut sim, session, "up_gr 35 6 0");
    assert_eq!(upgrade(&sim, CARD), 1);
    assert_eq!(gold(&sim), 10_000, "no gold");
    assert_eq!(
        [4, 5, 6].map(|slot| amount(&sim, ETC(slot))),
        [99, 99, 99],
        "no materials, no souls"
    );
    assert_eq!(amount(&sim, MAIN(6)), 0, "both scrolls spent");
    audit_clean(&sim);
}

/// The sigil (`[sigil]`: none in the client, the synthetic 1238 below +15): a free protected attempt on the card its
/// `u_i` points at.
#[test]
fn the_sigil_upgrades_the_card_it_points_at_below_its_upgrade() {
    let cards = vec![
        (CARD, card(1, 50, 0, 1, Perfection::NONE)),
        (OTHER, card(2, 50, 15, 10, Perfection::NONE)),
    ];
    let (mut sim, session) = entered(10_000, card_items(cards));
    force(&mut sim, &["success"]);
    let lines = exchange(&mut sim, session, "u_i 1 1 1 7 0 0 6 0");
    assert!(has(&lines, "msg 0 Specialist Card upgraded successfully!"), "{lines:?}");
    assert_eq!(upgrade(&sim, CARD), 1);
    assert_eq!(amount(&sim, MAIN(7)), 1);
    let lines = exchange(&mut sim, session, "u_i 1 1 1 7 0 0 6 1");
    assert!(has(&lines, "msg 0 You can't use this item."), "+15: {lines:?}");
    assert_eq!(amount(&sim, MAIN(7)), 1, "kept");
    audit_clean(&sim);
}

/// Perfection: the roll, then the points, then the value by weight among those below 50 (D139); the gold and the
/// group's stones spent either way.
#[test]
fn perfection_adds_its_points_to_a_drawn_value_and_none_passes_50() {
    let mut near = Perfection::NONE;
    near.count = 10;
    near.values[0] = 49;
    let mut full = Perfection::NONE;
    full.count = 90;
    full.values = [50; 8];
    let cards = vec![
        (CARD, card(1, 50, 0, 1, Perfection::NONE)),
        (OTHER, card(2, 1051, 0, 1, near)),
        (ItemPlace::Pocket(Pocket::Specialist, 2), card(3, 50, 0, 1, full)),
    ];
    let (mut sim, session) = entered(10_000, card_items(cards));
    open(&mut sim, session, "n_run 12 41 2 1");
    // Success, the points (one choice: 1), the value: 0 is attack.
    force(&mut sim, &["success", "0", "0"]);
    let lines = exchange(&mut sim, session, "up_gr 41 6 0");
    assert!(has(&lines, "msg 0 Perfection successful: Attack +1"), "{lines:?}");
    assert!(has(&lines, "gold 9500 0"), "{lines:?}");
    let perfection = progress(&sim, CARD).perfection;
    assert_eq!((perfection.count, perfection.values[0]), (1, 1));
    assert_eq!(amount(&sim, ETC(7)), 19);

    force(&mut sim, &["fail"]);
    let lines = exchange(&mut sim, session, "up_gr 41 6 0");
    assert!(has(&lines, "msg 0 SP Perfection failed!"), "{lines:?}");
    assert_eq!(progress(&sim, CARD).perfection.count, 1);
    assert_eq!(amount(&sim, ETC(7)), 18, "the stone spent anyway");

    // 2 points (the second choice of 1–2) on attack at 49: it stops at 50.
    force(&mut sim, &["success", "1", "0"]);
    let lines = exchange(&mut sim, session, "up_gr 41 6 1");
    assert!(has(&lines, "msg 0 Perfection successful: Attack +1"), "{lines:?}");
    let perfection = progress(&sim, OTHER).perfection;
    assert_eq!((perfection.count, perfection.values[0]), (11, 50));
    // Attack at 50 is not drawn: the first number now falls on defence.
    force(&mut sim, &["success", "0", "0"]);
    exchange(&mut sim, session, "up_gr 41 6 1");
    assert_eq!(progress(&sim, OTHER).perfection.values[..2], [50, 1]);

    let spent = gold(&sim);
    let lines = exchange(&mut sim, session, "up_gr 41 6 2");
    assert!(
        has(&lines, "msg 0 This Specialist Card can't be perfected any further."),
        "{lines:?}"
    );
    assert_eq!(gold(&sim), spent, "nothing spent");
    audit_clean(&sim);
}

/// The draw of a value counts only those below 50, by weight.
#[test]
fn the_perfection_draw_skips_the_values_at_50() {
    use system_upgrades::perfection::{pick, weights};
    let rules = content();
    let table = rules.specialists().cards().perfection_weights;
    let open = weights(&table, [50, 0, 0, 0, 0, 0, 0, 50]);
    assert_eq!(open, [0, 4, 4, 4, 1, 1, 1, 0]);
    assert_eq!(pick(open, 0), Some(1));
    assert_eq!(pick(open, 3), Some(1));
    assert_eq!(pick(open, 4), Some(2));
    assert_eq!(pick(open, 14), Some(6));
    assert_eq!(pick(open, 15), None);
    assert_eq!(pick(weights(&table, [50; 8]), 0), None);
}

/// Council P7B U11: the soul revival stone brings a destroyed card back (the daily points full), held until stored;
/// on an intact card it does nothing and is kept.
///
/// Source: reference server, the upgrade item handler (soul revival stones).
#[test]
fn a_revival_stone_brings_a_destroyed_card_back() {
    let mut dead = card(1, 50, 3, 1, Perfection::NONE);
    let mut progress = dead.specialist();
    progress.destroyed = true;
    dead.set_specialist(progress);
    let items = card_items(vec![(CARD, dead), (OTHER, card(2, 50, 0, 1, Perfection::NONE))]);
    let mut items = items;
    items.push((MAIN(9), item(930, 1261, 2)));
    let (mut sim, session) = entered(0, items);
    // An intact card: nothing, the stone kept.
    assert!(exchange(&mut sim, session, "u_i 1 1 1 9 0 0 6 1").is_empty());
    assert_eq!(amount(&sim, MAIN(9)), 2);
    sim.store_mut().fail_next(1);
    let lines = exchange(&mut sim, session, "u_i 1 1 1 9 0 0 6 0");
    assert!(!has(&lines, "msg 0 Your Specialist Card soul"), "held: {lines:?}");
    assert!(!progress_of_card(&sim).destroyed, "revived in the world at once");
    sim.advance(10_000).expect("the shard runs");
    let lines = sim.received(session).expect("the session is open");
    assert!(
        has(&lines, "msg 0 Your Specialist Card soul has been resurrected!"),
        "{lines:?}"
    );
    assert!(has(&lines, "guri 13 1 1 1"), "{lines:?}");
    assert!(has(&lines, "sp "), "{lines:?}");
    assert_eq!((upgrade(&sim, CARD), amount(&sim, MAIN(9))), (3, 1));
    audit_clean(&sim);
}

fn progress_of_card(sim: &Simulator) -> SpecialistProgress {
    progress(sim, CARD)
}

/// PR #19 B2: a card the earlier code stored at rarity −2 (destroyed, with no progress) enters destroyed in its
/// progress, its rarity normal: it cannot be worn, `ivn` lists it −2, and a revival stone takes it.
#[test]
fn a_card_stored_at_rarity_minus_2_enters_destroyed_and_can_be_revived() {
    let mut dead = item(1, 50, 1);
    dead.upgrade = 3;
    dead.rarity = Rarity::MIN;
    let mut items = card_items(vec![(CARD, dead)]);
    items.push((MAIN(9), item(930, 1261, 1)));
    let (mut sim, session) = entered(0, items);
    let card = at(&sim, CARD).expect("the card");
    assert!(card.specialist().destroyed, "destroyed in its progress");
    assert_eq!(card.rarity.get(), 0, "one flag: the rarity is normal");
    // The fixture logged its creation at rarity −2; the settle is logged as a change, so the audit stays clean once
    // the inventory is saved.
    sim.advance(70_000).expect("the shard runs");
    audit_clean(&sim);
    let lines = exchange(&mut sim, session, "u_i 1 1 6 0");
    assert!(
        has(&lines, "msg 0 You can't wear destroyed Specialist Card."),
        "{lines:?}"
    );
    assert!(at(&sim, CARD).is_some(), "not worn");
    let mut lines = exchange(&mut sim, session, "u_i 1 1 1 9 0 0 6 0");
    sim.advance(10_000).expect("the shard runs");
    lines.extend(sim.received(session).expect("the session is open"));
    assert!(
        has(&lines, "msg 0 Your Specialist Card soul has been resurrected!"),
        "{lines:?}"
    );
    assert!(!progress(&sim, CARD).destroyed);
    assert_eq!(amount(&sim, MAIN(9)), 0, "the stone spent");
    audit_clean(&sim);
}

/// PR #19 B3: a card in the equipment pocket is answered as the inventory lists it: its perfections in the `ivn`
/// line's extra field, not a binding mark (one function writes both).
#[test]
fn a_perfected_card_in_the_equipment_pocket_is_answered_with_its_perfections() {
    let place = ItemPlace::Pocket(Pocket::Equipment, 0);
    let perfection = Perfection {
        count: 3,
        ..Perfection::NONE
    };
    let (mut sim, session) = entered(10_000, card_items(vec![(place, card(1, 50, 0, 1, perfection))]));
    open(&mut sim, session, "n_run 12 9 2 1");
    force(&mut sim, &["success"]);
    let lines = exchange(&mut sim, session, "up_gr 9 0 0");
    assert!(has(&lines, "msg 0 Specialist Card upgraded successfully!"), "{lines:?}");
    assert!(has(&lines, "ivn 0 0.50.0.1.3.0"), "the perfections: {lines:?}");
    audit_clean(&sim);
}

/// PR #19 B4: once a player's answer is held, what is sent to it later waits behind it, in order. A wings change is
/// held while its save fails; turning back (`sl 0`) meanwhile is answered behind it, so once the save is stored the
/// client's last `c_mode` is the untransformed one, not the held transformed look.
#[test]
fn a_turn_back_while_the_wings_change_is_held_is_answered_after_it() {
    let worn = ItemPlace::Worn(EquipSlot::Specialist);
    let items = vec![
        (worn, card(1, 50, 1, 1, Perfection::NONE)),
        (MAIN(9), item(930, 1247, 1)),
    ];
    let (mut sim, session) = entered_as((Class::Swordsman, 20, 10), 0, items);
    exchange(&mut sim, session, "sl 0");
    sim.advance(2_000).expect("the shard runs");
    sim.received(session).expect("the session is open");
    let lines = exchange(&mut sim, session, "sl 1");
    assert!(has(&lines, "c_mode 1 1 1 1 0 "), "transformed: {lines:?}");
    assert!(
        exchange(&mut sim, session, "u_i 1 1 1 9")
            .iter()
            .any(|line| line.starts_with("qna "))
    );
    sim.store_mut().fail_next(1);
    let mut lines = exchange(&mut sim, session, "#u_i^1^1^1^9^3");
    assert!(
        has(&lines, "say 1 1 11 Saving is delayed"),
        "the delay is told at once: {lines:?}"
    );
    lines.extend(exchange(&mut sim, session, "sl 0"));
    assert!(
        !has(&lines, "c_mode "),
        "the turn-back waits behind the held answer: {lines:?}"
    );
    sim.advance(10_000).expect("the shard runs");
    lines.extend(sim.received(session).expect("the session is open"));
    let modes: Vec<&str> = lines
        .iter()
        .filter(|line| line.starts_with("c_mode "))
        .map(String::as_str)
        .collect();
    assert_eq!(
        modes,
        ["c_mode 1 1 1 1 3 0 100 0", "c_mode 1 1 0 0 0 0 100 0"],
        "the held wings first, the untransformed look last"
    );
    assert_eq!(at(&sim, MAIN(9)).map(|item| item.amount), None, "the wings item spent");
    audit_clean(&sim);
}
