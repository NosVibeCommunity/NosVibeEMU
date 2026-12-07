//! A card the upgrades changed (task 7.7, D138, D139; `docs/spec/upgrades/specialists.md`): the buffs it keeps while
//! transformed (synthetic: wings design 1 card 21, design 2 cards 4 and 21; +18 card 22, +19 card 6, +20 card 25; the
//! blessing at +20: card 8 for a fire gem, card 2 without one), the wings items (1247 design 3; the look items 1240
//! designs 1–2 and 1246 designs 2–3 on design 2 or 3), the dragon gem 1239 (fire), a destroyed card.

use crate::support::*;
use content::Element;
use game_api::items::{ItemInstance, ItemPlace, SpecialistProgress};
use ids::{EquipSlot, ItemInstanceId, ItemVnum, Pocket};
use std::sync::Arc;

/// Hero `n` wearing the test card at `upgrade` with wings `design` and `gem`, and `items` in its pockets.
fn upgraded(
    n: u64,
    upgrade: u8,
    design: u8,
    gem: Option<Element>,
    items: &[(ItemPlace, u32, u16)],
) -> testkit::sim::CharacterRecord {
    let mut record = hero(n, Some(CARD), None, TOWN, (5, 5));
    let worn = record
        .items
        .items
        .iter_mut()
        .find(|(place, _)| *place == ItemPlace::Worn(EquipSlot::Specialist))
        .map(|(_, card)| card)
        .expect("the card");
    worn.upgrade = upgrade;
    worn.set_specialist(SpecialistProgress {
        wings: design,
        gem_element: gem,
        ..SpecialistProgress::NEW
    });
    for (index, &(place, vnum, amount)) in (0u64..).zip(items) {
        let item = ItemInstance::new(ItemInstanceId::new(n * 10 + 5 + index), ItemVnum::new(vnum), amount);
        record.items.items.push((place, item));
    }
    record.items.items.sort_by_key(|(place, _)| *place);
    record
}

/// The buffs of hero `n`, by card, sorted.
fn buffs(sim: &testkit::sim::Simulator, n: u64) -> Vec<u16> {
    let mut cards: Vec<u16> = player(sim, n)
        .effects
        .as_deref()
        .map(|effects| effects.buffs().iter().map(|buff| buff.card.get()).collect())
        .unwrap_or_default();
    cards.sort_unstable();
    cards
}

fn worn(sim: &testkit::sim::Simulator, n: u64) -> SpecialistProgress {
    player(sim, n)
        .items()
        .worn_in(EquipSlot::Specialist)
        .expect("the card")
        .specialist()
}

/// D139: transformed, the card keeps its wings design's buffs, its upgrade's (+18 to +20) and at +20 the blessing of
/// its gem's element (card 2 without a gem); turning back ends them.
///
/// Source: reference server, the transform handler (the blessing by gem element at +20, the upgrade's buff, the
/// wings' buffs) and the untransform handler (the upgrade's buff removed).
#[test]
fn the_card_keeps_its_wings_upgrade_and_blessing_buffs_while_transformed() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, upgraded(1, 20, 2, Some(Element::Fire), &[]));
    transform(&mut sim, one);
    assert_eq!(buffs(&sim, 1), [4, 8, 21, 25]);
    send(&mut sim, one, &["sl 0"]);
    assert!(buffs(&sim, 1).is_empty(), "turning back ends them");

    let (two, _) = enter(&mut sim, upgraded(2, 18, 0, None, &[]));
    transform(&mut sim, two);
    assert_eq!(buffs(&sim, 2), [22], "+18: its buff, no blessing");
    let (three, _) = enter(&mut sim, upgraded(3, 20, 0, None, &[]));
    transform(&mut sim, three);
    assert_eq!(buffs(&sim, 3), [2, 25], "+20 without a gem: the blessing of no element");
}

/// A reload of `specialists.toml` (the blessing's card of fire changed) ends the old card and lands the new one on
/// every transformed player (the specialists system's reconciler, D139).
#[test]
fn a_reload_of_the_blessing_swaps_the_running_buff() {
    let mut sim = game();
    let (one, _) = enter(&mut sim, upgraded(1, 20, 0, Some(Element::Fire), &[]));
    transform(&mut sim, one);
    assert_eq!(buffs(&sim, 1), [8, 25]);
    let current = content();
    let text = std::str::from_utf8(current.source().file("specialists.toml").unwrap()).unwrap();
    let changed = text.replacen("{ element = 1, card = 8 }", "{ element = 1, card = 20 }", 1);
    assert_ne!(changed, text);
    let mut changes = content::ChangeSet::new();
    changes.write("specialists.toml", changed.into_bytes());
    let (next, diff, _) = content::prepare(&current, changes).unwrap().into_parts();
    sim.commit_content(Arc::new(next), Arc::new(diff)).unwrap();
    assert_eq!(buffs(&sim, 1), [20, 25]);
    assert!(sim.check_content().is_empty());
}

/// A wings item while transformed asks first, then sets the design (its buffs follow) and resets the look; the look
/// items set only the look, drawn among their designs but the one shown; a colour changer needs its own wings.
/// `c_mode` draws the look, `slinfo` names the wings items.
///
/// Source: reference server, the wings, random wings and retro wings item handlers.
#[test]
fn wings_set_the_design_and_look_items_only_the_look() {
    let mut sim = game();
    let items = [
        (ItemPlace::Pocket(Pocket::Main, 0), 1247, 1),
        (ItemPlace::Pocket(Pocket::Main, 1), 1240, 2),
        (ItemPlace::Pocket(Pocket::Main, 2), 1246, 2),
    ];
    let (one, _) = enter(&mut sim, upgraded(1, 1, 2, None, &items));
    let lines = send(&mut sim, one, &["u_i 1 1 1 0"]);
    assert_eq!(
        with(&lines, "msg"),
        ["msg 0 You are not wearing a Specialist Card!"],
        "untransformed"
    );
    transform(&mut sim, one);
    assert_eq!(buffs(&sim, 1), [4, 21]);

    let lines = send(&mut sim, one, &["u_i 1 1 1 0"]);
    assert_eq!(
        with(&lines, "qna"),
        ["qna #u_i^1^1^1^0^3 Do you want to change your specialist wings?"]
    );
    let lines = send(&mut sim, one, &["#u_i^1^1^1^0^3"]);
    assert_eq!(with(&lines, "c_mode"), ["c_mode 1 1 2 1 3 0 100 0"], "{lines:?}");
    assert!(
        with(&lines, "slinfo")[0].ends_with(" 0 1247 0 0"),
        "design 3's wings item, no look: {lines:?}"
    );
    assert_eq!((worn(&sim, 1).wings, worn(&sim, 1).wings_look), (3, 0));
    assert!(buffs(&sim, 1).is_empty(), "design 3 gives none");

    // The colour changer needs design 2 or 3 shown: 3 is, so it draws 2 (the only other).
    let lines = send(&mut sim, one, &["#u_i^1^1^1^2^3"]);
    assert_eq!(with(&lines, "c_mode"), ["c_mode 1 1 2 1 2 0 100 0"], "{lines:?}");
    assert!(with(&lines, "slinfo")[0].ends_with(" 0 1247 71 1"), "{lines:?}");
    assert_eq!((worn(&sim, 1).wings, worn(&sim, 1).wings_look), (3, 2));
    assert!(buffs(&sim, 1).is_empty(), "the look gives no buff");

    // The random wings draw among 1 and 2 but the shown 2: 1.
    send(&mut sim, one, &["#u_i^1^1^1^1^3"]);
    assert_eq!(worn(&sim, 1).wings_look, 1);
    // Now the colour changer refuses: design 1 is shown.
    let lines = send(&mut sim, one, &["#u_i^1^1^1^2^3"]);
    assert!(
        lines
            .iter()
            .any(|line| line.ends_with("You only can use this item if you are using a Retro Wings.")),
        "{lines:?}"
    );
    assert!(
        player(&sim, 1)
            .items()
            .get(ItemPlace::Pocket(Pocket::Main, 2))
            .is_some(),
        "the refused changer is kept"
    );
}

/// D138: a destroyed card does not transform (ours: the reference cannot wear one).
#[test]
fn a_destroyed_card_does_not_transform() {
    let mut sim = game();
    let mut record = upgraded(1, 1, 0, None, &[]);
    if let Some((_, card)) = record
        .items
        .items
        .iter_mut()
        .find(|(place, _)| *place == ItemPlace::Worn(EquipSlot::Specialist))
    {
        let mut progress = card.specialist();
        progress.destroyed = true;
        card.set_specialist(progress);
    }
    let (one, _) = enter(&mut sim, record);
    let lines = send(&mut sim, one, &["sl 0"]);
    assert_eq!(with(&lines, "msg"), ["msg 0 You can't wear destroyed Specialist Card."]);
    assert!(player(&sim, 1).fight.specialist_bar.is_none(), "no bar");
}

/// A dragon gem sets a +20 card's element; below +20 the modal, nothing spent. `slinfo` shows the element.
///
/// Source: reference server, the dragon gem item handler.
#[test]
fn a_dragon_gem_sets_the_element_of_a_plus_20_card() {
    let mut sim = game();
    let card = |upgrade| {
        let mut card = ItemInstance::new(ItemInstanceId::new(0), CARD, 1);
        card.upgrade = upgrade;
        card
    };
    let mut record = upgraded(1, 0, 0, None, &[(ItemPlace::Pocket(Pocket::Main, 0), 1239, 2)]);
    for (slot, upgrade) in [(0u8, 20u8), (1, 19)] {
        let mut item = card(upgrade);
        item.id = ItemInstanceId::new(100 + u64::from(slot));
        record
            .items
            .items
            .push((ItemPlace::Pocket(Pocket::Specialist, slot), item));
    }
    record.items.items.sort_by_key(|(place, _)| *place);
    let (one, _) = enter(&mut sim, record);
    let lines = send(&mut sim, one, &["u_i 1 1 1 0 0 0 6 1"]);
    assert_eq!(
        with(&lines, "modal"),
        ["modal 1 Only Specialist Cards upgraded to +20 or higher can be enchanted with a dragon element."]
    );
    let lines = send(&mut sim, one, &["u_i 1 1 1 0 0 0 6 0"]);
    assert_eq!(
        with(&lines, "msg"),
        ["msg 0 The Specialist Card has been enchanted with a dragon element."]
    );
    let gem = player(&sim, 1)
        .items()
        .get(ItemPlace::Pocket(Pocket::Specialist, 0))
        .map(|card| card.specialist().gem_element);
    assert_eq!(gem, Some(Some(Element::Fire)));
    assert_eq!(
        player(&sim, 1)
            .items()
            .get(ItemPlace::Pocket(Pocket::Main, 0))
            .map(|gem| gem.amount),
        Some(1)
    );
    let lines = send(&mut sim, one, &["eqinfo 10 0"]);
    assert!(
        with(&lines, "slinfo")[0].ends_with(" 1 0 0 0"),
        "gem element 1: {lines:?}"
    );
}
