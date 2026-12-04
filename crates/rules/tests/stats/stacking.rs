//! The stacking rules (`docs/spec/stats/sheet.md` §3.3; the owner's BCard catalogue §2.1, R1–R8): sums, the highest
//! wins, per-source entries, conditional entries, states, unknown effects, stated caps; the build is deterministic
//! and its buffers stop growing.

use crate::stats::support::{TestGear, Worn, items, sheet_on, with};
use effects::{Bucket, Condition, Op, StatId, StateFlag};
use ids::{Class, EquipSlot};
use rules::stats::{Holder, StatSheet, Target};

/// Content with test items 2000 and up: (vnum, slot, effects).
fn content(entries: &[(u32, &str, &str)]) -> content::Content {
    with(&[("items/02.toml", &items(entries))])
}

/// Gear wearing each test item in its slot.
fn wearing(entries: &[(u32, &str, &str)]) -> TestGear {
    TestGear::wearing(
        entries
            .iter()
            .map(|&(vnum, slot, _)| Worn::new(EquipSlot::from_name(slot).unwrap(), vnum)),
    )
}

fn build(entries: &[(u32, &str, &str)]) -> StatSheet {
    sheet_on(&content(entries), Class::Adventurer, 10, &wearing(entries))
}

/// R2 (catalogue §2.1; reference server, `GetBCardInformation`): values of one stat from different sources add; an
/// `x2` value lowers the stat (its own decode row, 3.12 "all attacks are decreased").
#[test]
fn values_of_one_stat_add_across_sources() {
    let entries = [
        (2000, "ring", r#"{ bcard = "3.1", first = 5 }"#),
        (2001, "necklace", r#"{ bcard = "3.1", first = 7 }"#),
        (2002, "bracelet", r#"{ bcard = "3.1", first = -3 }"#),
    ];
    let content = content(&entries);
    let gear = wearing(&entries).tattoo(0, 700, 0);
    let sheet = sheet_on(&content, Class::Adventurer, 10, &gear);
    assert_eq!(sheet.total(StatId::AttackFlatAll), 5 + 7 - 3 + 10);
    assert_eq!(sheet.sources_of(Target::Stat(StatId::AttackFlatAll)).count(), 4);
}

/// Plan D62 ("conditional apart"): an effect with a condition never enters a total; it is listed with its condition
/// and value (71.4 `x1`: damage received in PvP −10 %).
#[test]
fn a_conditional_effect_is_kept_apart() {
    let sheet = build(&[(2000, "ring", r#"{ bcard = "71.4", first = 10 }"#)]);
    assert_eq!(sheet.bucket(Bucket::TotalPvpTaken), 0);
    let [entry] = sheet.conditional() else {
        panic!("{:?}", sheet.conditional())
    };
    assert_eq!(
        (entry.target, entry.value, entry.effect.condition),
        (Target::Bucket(Bucket::TotalPvpTaken), -10, Condition::Pvp)
    );
    assert_eq!(
        sheet.contributions()[usize::from(entry.contribution)].condition,
        Condition::Pvp
    );
}

/// R3 (catalogue §2.1): a chance-and-value sub-type rolls per source and is never summed: each source keeps its own
/// entry (81.2, forced-move resistance).
#[test]
fn per_source_values_are_never_summed() {
    let sheet = build(&[
        (2000, "ring", r#"{ bcard = "81.2", first = 20 }"#),
        (2001, "necklace", r#"{ bcard = "81.2", first = 30 }"#),
    ]);
    assert_eq!(sheet.total(StatId::ForcedMoveResist), 0);
    // In build order: the necklace (slot 6) before the ring (slot 7).
    let values: Vec<_> = sheet.apart().iter().map(|entry| entry.value).collect();
    assert_eq!(values, [30, 20]);
}

/// Catalogue §2.5 (`see_hidden.*`: max): the highest source counts, whatever the order.
#[test]
fn a_highest_wins_stat_keeps_the_highest_source() {
    let low_first = build(&[
        (2000, "ring", r#"{ bcard = "47.3", first = 3 }"#),
        (2001, "necklace", r#"{ bcard = "47.3", first = 5 }"#),
    ]);
    let high_first = build(&[
        (2000, "ring", r#"{ bcard = "47.3", first = 5 }"#),
        (2001, "necklace", r#"{ bcard = "47.3", first = 3 }"#),
    ]);
    assert_eq!(low_first.total(StatId::SeeHiddenRadius), 5);
    assert_eq!(high_first.total(StatId::SeeHiddenRadius), 5);
}

/// A setter (6.5, a fixed critical chance) replaces a value instead of adding: kept apart with its operation.
#[test]
fn a_setter_is_kept_apart() {
    let sheet = build(&[(2000, "ring", r#"{ bcard = "6.5", first = 10 }"#)]);
    assert_eq!(sheet.total(StatId::CritFixedChance), 0);
    let [entry] = sheet.apart() else { panic!() };
    assert_eq!((entry.op(), entry.value), (Op::Set, 10));
}

/// A state of a worn item holds while it is worn (17.5: morale ignored).
#[test]
fn a_passive_state_is_in_the_state_set() {
    let sheet = build(&[(2000, "ring", r#"{ bcard = "17.5" }"#)]);
    assert!(sheet.states().contains(StateFlag::MoraleIgnoreTarget));
    assert_eq!(sheet.states().iter().count(), 1);
}

/// Catalogue §6.1: an effect no source explains adds nothing and is listed as unknown (61.1).
#[test]
fn an_unknown_effect_is_listed_and_adds_nothing() {
    let sheet = build(&[(2000, "ring", r#"{ bcard = "61.1", first = 4 }"#)]);
    let [index] = sheet.unknown() else { panic!() };
    assert_eq!(sheet.contributions()[usize::from(*index)].target, Target::Unknown);
}

/// R5 (the client's text: "max. 80 %"): cooldown reduction is capped when the total is read; the raw sum stays.
#[test]
fn a_stated_cap_bounds_the_total() {
    let sheet = build(&[
        (2000, "ring", r#"{ bcard = "17.4", first = -50 }"#),
        (2001, "necklace", r#"{ bcard = "17.4", first = -50 }"#),
    ]);
    assert_eq!(sheet.raw_total(StatId::CooldownPct), -100);
    assert_eq!(sheet.total(StatId::CooldownPct), -80);
}

/// Plan D62: the build is a pure function of its inputs, in a fixed order; a rebuild into a used sheet gives the
/// same sheet, and its lists do not grow again (the allocation count is measured in `testkit`'s budgets).
#[test]
fn a_rebuild_is_deterministic_and_reuses_its_buffers() {
    let entries = [
        (
            2000,
            "ring",
            r#"{ bcard = "3.1", first = 5 }, { bcard = "81.2", first = 20 }"#,
        ),
        (
            2001,
            "main_weapon",
            r#"{ bcard = "71.4", first = 10 }, { bcard = "25.1", first = 4, second = 1, cast = 1 }"#,
        ),
    ];
    let content = content(&entries);
    let gear = wearing(&entries).tattoo(1, 701, 2);
    let holder = Holder {
        class: Class::Archer,
        level: 30,
    };
    let mut sheet = StatSheet::new();
    sheet.rebuild(holder, &gear, &content);
    let first = sheet.clone();
    let bytes = sheet.heap_bytes();
    let other = Holder {
        class: Class::Mage,
        level: 1,
    };
    sheet.rebuild(other, &TestGear::default(), &content);
    sheet.rebuild(holder, &gear, &content);
    assert_eq!(sheet, first);
    assert_eq!(sheet.heap_bytes(), bytes);
}
