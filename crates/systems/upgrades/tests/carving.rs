//! Shells, the shell upgrade, rune carving and tattoos (task 7.6, `docs/spec/upgrades/{shells,runes,tattoos}.md`) on
//! the synthetic tables: the shell 1100 (full, weapon), the heroic weapon 65 (level 10), the weapon 1 (level 1), the
//! shell items 1211–1218, the carving items 1219–1225, the tattoo book 900 (skills 700, 701) and items 1229–1232.

use super::*;
use game_api::items::{RuneLine, RuneLines, ShellLine, ShellLines};
use ids::{RuneId, ShellOptionId, SkillVnum};

const SHELL: ItemPlace = ItemPlace::Pocket(Pocket::Equipment, 1);
const MAIN: fn(u8) -> ItemPlace = |slot| ItemPlace::Pocket(Pocket::Main, slot);
const ETC: fn(u8) -> ItemPlace = |slot| ItemPlace::Pocket(Pocket::Etc, slot);

fn amount(sim: &Simulator, place: ItemPlace) -> u16 {
    at(sim, place).map_or(0, |item| item.amount)
}

/// A level-`level` shell of rarity 1, unidentified.
fn shell(id: u64, level: u8) -> ItemInstance {
    let mut shell = item(id, 1100, 1);
    shell.upgrade = level;
    shell.rarity = Rarity::new(1).unwrap();
    shell
}

/// `item` with shell lines of option 1 and 9, both C, at weights `w`.
fn shelled(mut item: ItemInstance, w: [u8; 2]) -> ItemInstance {
    let line = |option, value, weight| ShellLine {
        grade: content::ShellGrade::C,
        option: ShellOptionId::new(option),
        value,
        weight,
    };
    let lines = Box::new([line(1, 12, w[0]), line(9, 4, w[1])]);
    item.lines = Some(Box::new(Lines {
        shell: Some(ShellLines::new(1, lines)),
        ..Lines::default()
    }));
    item
}

fn weights(sim: &Simulator, place: ItemPlace) -> Vec<u8> {
    at(sim, place)
        .and_then(|item| item.lines.as_deref())
        .and_then(|lines| lines.shell.as_ref())
        .map(|shell| shell.lines.iter().map(|line| line.weight).collect())
        .unwrap_or_default()
}

/// The `u_i` of the item at `pocket`/`slot` pointed at the equipment slot `target`, in the client's layout (the
/// reference's split counts the keep-alive number first: its fields 8 and 9 are the seventh and eighth here).
fn use_on(pocket: u8, slot: u8, target: u8) -> String {
    format!("u_i 1 1 {pocket} {slot} 0 0 0 {target}")
}

#[test]
fn the_target_of_a_u_i_is_its_seventh_and_eighth_fields() {
    assert_eq!(
        system_upgrades::cellons::target("u_i 1 1 1 4 1 1 0 3"),
        Some(ItemPlace::Pocket(Pocket::Equipment, 3))
    );
    assert_eq!(
        system_upgrades::cellons::target("u_i 1^1^1^4^0^0^2^5"),
        Some(ItemPlace::Pocket(Pocket::Etc, 5))
    );
    assert_eq!(system_upgrades::cellons::target("u_i 1 1 1 4"), None);
    assert_eq!(system_upgrades::cellons::answer("u_i 1 1 1 4 1 1 0 3"), Some(1));
}

#[test]
fn a_pearl_identifies_a_shell_and_spends_level_over_ten_plus_rarity_pearls() {
    let (mut sim, session) = entered(0, vec![(SHELL, shell(1, 10)), (MAIN(5), item(10, 1211, 5))]);
    assert_eq!(exchange(&mut sim, session, "u_i 1 1 1 5"), ["guri 18 0 0 1"]);
    // The first line's option by weight (value 0: option 1), then its value (0: the lowest).
    force(&mut sim, &["0", "0"]);
    let lines = exchange(&mut sim, session, "guri 204 0 1 0");
    assert!(has(&lines, "msg 0 Shell identified!"), "{lines:?}");
    assert_eq!(amount(&sim, MAIN(5)), 3, "10 / 10 + rarity 1 = 2 pearls");
    let shell = at(&sim, SHELL)
        .and_then(|item| item.lines.as_deref())
        .and_then(|l| l.shell.clone());
    let shell = shell.expect("identified");
    assert_eq!((shell.level, shell.lines.len()), (10, 1));
    assert_eq!(
        (shell.lines[0].option.get(), shell.lines[0].value),
        (1, 1),
        "11 × 10 / 100 = 1"
    );
    // Identified already: refused, nothing spent; an item that is no shell: nothing (not the reference's any item).
    let lines = exchange(&mut sim, session, "guri 204 0 1 0");
    assert!(
        has(&lines, "msg 0 Options of this shell are already identified."),
        "{lines:?}"
    );
    assert!(exchange(&mut sim, session, "guri 204 0 5 1").is_empty());
    assert_eq!(amount(&sim, MAIN(5)), 3);
    audit_clean(&sim);
}

#[test]
fn a_shell_goes_on_after_the_question_and_binds_the_item() {
    let mut identified = shell(1, 1);
    identified.lines = shelled(item(0, 1, 1), [0, 0]).lines;
    let (mut sim, session) = entered(0, vec![(WEAPON, item(2, 1, 1)), (SHELL, identified)]);
    // Rarity: the weapon's 0 is below the shell's 1.
    let lines = exchange(&mut sim, session, "u_i 1 1 0 1 1 1 0 0");
    assert!(has(&lines, "msg 0 The shell rarity must be the same"), "{lines:?}");
    let mut weapon = item(2, 1, 1);
    weapon.rarity = Rarity::new(1).unwrap();
    let mut identified = shell(1, 1);
    identified.lines = shelled(item(0, 1, 1), [0, 0]).lines;
    let (mut sim, session) = entered(0, vec![(WEAPON, weapon), (SHELL, identified)]);
    let lines = exchange(&mut sim, session, &use_on(0, 1, 0));
    assert!(has(&lines, "qna #u_i^1^1^0^1^1^1^0^0 Do you want to add"), "{lines:?}");
    let lines = exchange(&mut sim, session, "u_i 1 1 0 1 1 1 0 0");
    assert!(has(&lines, "msg 0 Shell options have been added."), "{lines:?}");
    assert!(at(&sim, SHELL).is_none(), "the shell is spent");
    let weapon = at(&sim, WEAPON).expect("the weapon");
    assert_eq!(weapon.bound, Some(ME));
    assert_eq!(
        weapon
            .lines
            .as_deref()
            .and_then(|l| l.shell.as_ref())
            .map(|s| s.lines.len()),
        Some(2)
    );
    audit_clean(&sim);
}

#[test]
fn a_second_shell_is_lost_one_time_in_two_and_the_eraser_clears_the_shell() {
    let mut weapon = shelled(item(2, 1, 1), [0, 0]);
    weapon.rarity = Rarity::new(1).unwrap();
    let mut identified = shell(1, 1);
    identified.lines = shelled(item(0, 1, 1), [0, 0]).lines;
    let (mut sim, session) = entered(
        0,
        vec![(WEAPON, weapon), (SHELL, identified), (MAIN(5), item(10, 1212, 1))],
    );
    force(&mut sim, &["fail"]);
    let lines = exchange(&mut sim, session, "u_i 1 1 0 1 1 1 0 0");
    assert!(
        has(&lines, "msg 0 The shell was destroyed because you failed to insert it."),
        "{lines:?}"
    );
    assert!(at(&sim, SHELL).is_none(), "the shell is lost");
    // The magic eraser.
    let lines = exchange(&mut sim, session, &use_on(1, 5, 0));
    assert!(has(&lines, "msg 0 The option has been erased."), "{lines:?}");
    assert!(at(&sim, WEAPON).and_then(|item| item.lines.as_ref()).is_none());
    let lines = exchange(&mut sim, session, &use_on(1, 5, 0));
    assert!(lines.is_empty() || !has(&lines, "msg 0 The option has been erased."));
    audit_clean(&sim);
}

fn upgrade_materials() -> Vec<(ItemPlace, ItemInstance)> {
    vec![
        (ETC(4), item(20, 1218, 40)),
        (MAIN(5), item(21, 1213, 2)),
        (MAIN(6), item(22, 1214, 2)),
        (MAIN(7), item(23, 1215, 1)),
        (MAIN(8), item(24, 1216, 1)),
        (MAIN(9), item(25, 1217, 1)),
    ]
}

#[test]
fn the_shell_upgrade_raises_one_eligible_line_and_shows_su_suc() {
    let mut items = upgrade_materials();
    items.push((WEAPON, shelled(item(1, 65, 1), [0, 0])));
    let (mut sim, session) = entered(10_000, items);
    assert_eq!(
        exchange(&mut sim, session, "req_info 14 0"),
        ["su_suc 1 0 0 2 1.1.12.0 1.9.4.0 100"]
    );
    assert_eq!(exchange(&mut sim, session, "u_i 1 1 1 6"), ["guri 12 1 1 118 151"]);
    // Success, the second eligible line.
    force(&mut sim, &["success", "1"]);
    let lines = exchange(&mut sim, session, "up_gr 104 0 0 0");
    assert!(has(&lines, "su_suc 2 0 1 2 1.1.12.0 1.9.4.1 100"), "{lines:?}");
    assert!(has(&lines, "msg 0 Shell upgrade succeeded."), "{lines:?}");
    assert!(has(&lines, "gold 9000 0"), "{lines:?}");
    assert_eq!(weights(&sim, WEAPON), [0, 1]);
    assert_eq!(amount(&sim, ETC(4)), 38);
    assert_eq!(at(&sim, WEAPON).and_then(|item| item.bound), Some(ME), "bound");
    // One weighted line per grade: only line 1 may rise again; then the most weight of a C shell (2) is reached.
    force(&mut sim, &["success", "0"]);
    exchange(&mut sim, session, "up_gr 104 0 0 0");
    assert_eq!(weights(&sim, WEAPON), [0, 2]);
    let lines = exchange(&mut sim, session, "up_gr 104 0 0 0");
    assert!(
        has(&lines, "say 1 1 10 The shell is already at maximum upgrade level."),
        "{lines:?}"
    );
    audit_clean(&sim);
}

#[test]
fn a_shell_downgrade_lowers_the_last_raised_line_unless_a_scroll_protects() {
    let mut items = upgrade_materials();
    let mut weapon = shelled(item(1, 65, 1), [1, 0]);
    if let Some(shell) = weapon.lines.as_deref_mut().and_then(|l| l.shell.as_mut()) {
        shell.last = Some(0);
    }
    items.push((WEAPON, weapon));
    let (mut sim, session) = entered(10_000, items);
    // Premium protects: the scroll spent, the weight kept.
    force(&mut sim, &["downgrade"]);
    let lines = exchange(&mut sim, session, "up_gr 104 0 0 150");
    assert!(
        has(&lines, "msg 0 Shell upgrade failed, but protection prevented ruin."),
        "{lines:?}"
    );
    assert_eq!((weights(&sim, WEAPON), amount(&sim, MAIN(5))), (vec![1, 0], 1));
    // Unprotected: the last raised line loses its weight.
    force(&mut sim, &["downgrade"]);
    let lines = exchange(&mut sim, session, "up_gr 104 0 0 0");
    assert!(
        has(&lines, "msg 0 Shell upgrade failed and the item was ruined."),
        "{lines:?}"
    );
    assert_eq!(weights(&sim, WEAPON), [0, 0]);
    // Divine always succeeds, nothing drawn for the outcome: the line pick only.
    force(&mut sim, &["0"]);
    exchange(&mut sim, session, "up_gr 104 0 0 152");
    assert_eq!((weights(&sim, WEAPON), amount(&sim, MAIN(7))), (vec![1, 0], 0));
    // The solvent takes the last raised weight off, once; the purifier clears every weight.
    let lines = exchange(&mut sim, session, &use_on(1, 8, 0));
    assert!(has(&lines, "msg 0 Shell option downgraded."), "{lines:?}");
    assert_eq!(weights(&sim, WEAPON), [0, 0]);
    let lines = exchange(&mut sim, session, &use_on(1, 9, 0));
    assert!(
        has(&lines, "msg 0 There are no shell options that can be upgraded."),
        "{lines:?}"
    );
    assert_eq!(amount(&sim, MAIN(9)), 1, "the purifier is kept");
    audit_clean(&sim);
}

#[test]
fn a_powerful_failure_may_keep_the_materials_and_costs_half_the_gold() {
    let mut items = upgrade_materials();
    items.push((WEAPON, shelled(item(1, 65, 1), [0, 0])));
    let (mut sim, session) = entered(10_000, items);
    // Fail, then the keep draw 0 (below 5000: kept).
    force(&mut sim, &["fail", "0"]);
    let lines = exchange(&mut sim, session, "up_gr 104 0 0 151");
    assert!(has(&lines, "gold 9500 0"), "{lines:?}");
    assert_eq!((amount(&sim, ETC(4)), amount(&sim, MAIN(6))), (40, 1));
    audit_clean(&sim);
}

#[test]
fn the_sheet_counts_a_weighted_shell_line() {
    // The sheet's rule is `rules::items::shells::line_value`: tested in `rules` (stats::sources); here its pure parts.
    use content::ShellGrade::{A, C};
    use rules::items::shells::{display, eligible, most_weight};
    assert_eq!(most_weight([C, A].into_iter()), 6);
    assert_eq!(display(&[(C, 1), (A, 2)]), 63);
    assert!(!eligible(&[(C, 1), (C, 0)], 1), "one weighted line per grade");
    assert!(eligible(&[(C, 1), (C, 0)], 0));
    assert!(!eligible(&[(C, 2)], 0), "at most 2");
}

fn rune_items() -> Vec<(ItemPlace, ItemInstance)> {
    vec![
        (ETC(4), item(30, 1225, 40)),
        (MAIN(5), item(31, 1219, 2)),
        (MAIN(6), item(32, 1220, 1)),
        (MAIN(7), item(33, 1222, 1)),
        (MAIN(8), item(34, 1223, 1)),
        (MAIN(9), item(35, 1224, 1)),
    ]
}

fn runes_of(sim: &Simulator) -> Option<RuneLines> {
    at(sim, WEAPON)
        .and_then(|item| item.lines.as_deref())
        .and_then(|l| l.runes.clone())
}

/// Council P7B U5: a carving scroll opens the client's window for it (fortune 93, premium 89, super premium 107), not
/// the `up_gr` type the window then sends.
#[test]
fn a_carving_scroll_opens_the_clients_window() {
    let mut items = rune_items();
    items.push((MAIN(10), item(36, 1221, 1)));
    let (mut sim, session) = entered(0, items);
    for (slot, window) in [(5, 93), (6, 89), (10, 107)] {
        assert_eq!(
            exchange(&mut sim, session, &format!("u_i 1 1 1 {slot}")),
            [format!("guri 12 1 1 {window} 0")]
        );
    }
}

#[test]
fn a_carving_success_draws_a_rune_and_answers_ru_suc() {
    let mut items = rune_items();
    items.push((WEAPON, item(1, 1, 1)));
    let (mut sim, session) = entered(50_000, items);
    force(&mut sim, &["success", "0"]);
    let lines = exchange(&mut sim, session, "up_gr 83 1 0 0");
    assert!(
        has(&lines, "ru_suc 0 3.0.28.0.1 2448 1 1"),
        "rune 1 at tier 1: {lines:?}"
    );
    assert!(has(&lines, "gold 47000 0"), "{lines:?}");
    assert!(has(&lines, "shop_end 2"), "{lines:?}");
    let runes = runes_of(&sim).expect("carved");
    assert_eq!((runes.level, runes.lines.len()), (1, 1));
    assert_eq!(amount(&sim, ETC(4)), 38);
    // A fortune-scroll ruin is protected: the scroll spent, the item not ruined.
    force(&mut sim, &["ruin"]);
    let lines = exchange(&mut sim, session, "up_gr 86 1 0 0");
    assert!(
        has(&lines, "say 1 1 11 The rune upgrade failed, but the scroll kept"),
        "{lines:?}"
    );
    assert_eq!(amount(&sim, MAIN(5)), 1);
    assert!(!runes_of(&sim).expect("runes").ruined);
    // Unprotected: ruined; then refused until the anvil repairs it.
    force(&mut sim, &["ruin"]);
    exchange(&mut sim, session, "up_gr 83 1 0 0");
    assert!(runes_of(&sim).expect("runes").ruined);
    let lines = exchange(&mut sim, session, "up_gr 83 1 0 0");
    assert!(has(&lines, "say 1 1 10 The equipment is damaged."), "{lines:?}");
    let lines = exchange(&mut sim, session, &use_on(1, 7, 0));
    assert!(
        has(&lines, "say 1 1 10 The damaged equipment has been repaired."),
        "{lines:?}"
    );
    assert!(!runes_of(&sim).expect("runes").ruined);
    audit_clean(&sim);
}

#[test]
fn the_solvent_takes_a_level_off_once_and_the_hammer_removes_the_runes() {
    let mut items = rune_items();
    let mut weapon = item(1, 1, 1);
    weapon.lines = Some(Box::new(Lines {
        runes: Some(RuneLines::new(
            2,
            Box::new([
                RuneLine {
                    rune: RuneId::new(1),
                    tier: 1,
                },
                RuneLine {
                    rune: RuneId::new(2),
                    tier: 1,
                },
            ]),
        )),
        ..Lines::default()
    }));
    items.push((WEAPON, weapon));
    let (mut sim, session) = entered(10_000, items);
    exchange(&mut sim, session, &use_on(1, 9, 0));
    let runes = runes_of(&sim).expect("runes");
    assert_eq!((runes.level, runes.lines.len(), runes.solvent_used), (1, 1, true));
    // The hammer: back to +0 without lines.
    let lines = exchange(&mut sim, session, &use_on(1, 8, 0));
    assert!(has(&lines, "say 1 1 10 The runes have been removed."), "{lines:?}");
    assert!(runes_of(&sim).is_none());
    audit_clean(&sim);
}

#[test]
fn carving_stops_when_every_rune_is_at_its_top() {
    // The synthetic weapon side holds two plain runes of three tiers: carved to +2 with both at tier 3 the third step
    // (a power step: no weapon power rune) has nothing to draw, so the attempt is refused before anything is spent.
    let mut items = rune_items();
    let mut weapon = item(1, 1, 1);
    weapon.lines = Some(Box::new(Lines {
        runes: Some(RuneLines::new(
            2,
            Box::new([
                RuneLine {
                    rune: RuneId::new(1),
                    tier: 3,
                },
                RuneLine {
                    rune: RuneId::new(2),
                    tier: 3,
                },
            ]),
        )),
        ..Lines::default()
    }));
    items.push((WEAPON, weapon));
    let (mut sim, session) = entered(10_000, items);
    let lines = exchange(&mut sim, session, "up_gr 83 1 0 0");
    assert!(has(&lines, "say 1 1 10 You can't carve any more runes"), "{lines:?}");
    assert_eq!(me(&sim).progress().gold(), 10_000);
}

fn tattoo_items() -> Vec<(ItemPlace, ItemInstance)> {
    vec![
        (MAIN(5), item(40, 900, 1)),
        (ETC(4), item(41, 1232, 40)),
        (MAIN(6), item(42, 1229, 1)),
        (MAIN(7), item(43, 1230, 1)),
        (MAIN(8), item(44, 1231, 3)),
    ]
}

fn tattoo(sim: &Simulator) -> Option<game_api::items::Tattoo> {
    me(sim).items().tattoos().iter().flatten().next().copied()
}

#[test]
fn a_tattoo_is_learned_upgraded_downgraded_and_removed() {
    let (mut sim, session) = entered(100_000, tattoo_items());
    // The book's second skill.
    force(&mut sim, &["1"]);
    let lines = exchange(&mut sim, session, "up_gr 81 1 5");
    assert!(has(&lines, "say 1 1 12 Applied the"), "{lines:?}");
    assert!(at(&sim, MAIN(5)).is_none(), "the book is spent");
    assert_eq!(tattoo(&sim).map(|t| (t.skill.get(), t.level)), Some((701, 0)));
    // Learning the same book again is refused (a skill of it is held).
    force(&mut sim, &["success"]);
    let lines = exchange(&mut sim, session, "up_gr 82 1 701");
    assert!(has(&lines, "say 1 1 12 Upgraded the"), "{lines:?}");
    assert_eq!(tattoo(&sim).map(|t| t.level), Some(1));
    // A protected downgrade keeps the level; an unprotected one lowers it.
    force(&mut sim, &["downgrade"]);
    let lines = exchange(&mut sim, session, "up_gr 85 1 701");
    assert!(
        has(&lines, "say 1 1 11 Major failure! However the Tattoo Safeguard Scroll"),
        "{lines:?}"
    );
    assert_eq!(tattoo(&sim).map(|t| t.level), Some(1));
    force(&mut sim, &["downgrade"]);
    exchange(&mut sim, session, "up_gr 82 1 701");
    assert_eq!(tattoo(&sim).map(|t| t.level), Some(0));
    // The pattern: to the design's other skill, the level kept.
    let lines = exchange(&mut sim, session, "tchange 1 701 700");
    assert!(has(&lines, "say 1 1 12 Switched to the"), "{lines:?}");
    assert_eq!(tattoo(&sim).map(|t| t.skill), Some(SkillVnum::new(700)));
    // Removed with the remover.
    let lines = exchange(&mut sim, session, "up_gr 82 2 700");
    assert!(has(&lines, "modal 1 Removed the"), "{lines:?}");
    assert!(tattoo(&sim).is_none());
    audit_clean(&sim);
}

/// Council P7B U15: `tchange 0` changes a tattoo to a skill of a design of another cast, with a crystal, keeping its
/// level; a cast already held, a cast of no design or no crystal is refused before anything is spent.
#[test]
fn a_crystal_changes_a_tattoo_to_another_design() {
    let learned = |items| {
        let (mut sim, session) = entered(100_000, items);
        force(&mut sim, &["1"]);
        exchange(&mut sim, session, "up_gr 81 1 5");
        force(&mut sim, &["success"]);
        exchange(&mut sim, session, "up_gr 82 1 701");
        assert_eq!(tattoo(&sim).map(|t| (t.skill.get(), t.level)), Some((701, 1)));
        (sim, session)
    };
    // No crystal.
    let (mut sim, session) = learned(tattoo_items());
    exchange(&mut sim, session, "tchange 0 701 18");
    assert_eq!(tattoo(&sim).map(|t| t.skill.get()), Some(701));

    let mut items = tattoo_items();
    items.push((MAIN(9), item(45, 1262, 2)));
    let (mut sim, session) = learned(items);
    let crystals = |sim: &Simulator| at(sim, MAIN(9)).map_or(0, |item| item.amount);
    // Its own cast, a cast of no design.
    for line in ["tchange 0 701 17", "tchange 0 701 99", "tchange 0 701"] {
        exchange(&mut sim, session, line);
        assert_eq!(tattoo(&sim).map(|t| t.skill.get()), Some(701), "{line}");
        assert_eq!(crystals(&sim), 2, "{line}");
    }
    let lines = exchange(&mut sim, session, "tchange 0 701 18");
    assert!(has(&lines, "say 1 1 12 Switched to the"), "{lines:?}");
    assert_eq!(tattoo(&sim).map(|t| (t.skill.get(), t.level)), Some((702, 1)));
    assert_eq!(crystals(&sim), 1);
    audit_clean(&sim);
}

/// Council P7B U17: a downgrade at level 0 without the safeguard scroll is a plain failure (nothing protected it).
#[test]
fn a_tattoo_downgrade_at_zero_without_the_scroll_fails_plainly() {
    let (mut sim, session) = entered(100_000, tattoo_items());
    force(&mut sim, &["1"]);
    exchange(&mut sim, session, "up_gr 81 1 5");
    force(&mut sim, &["downgrade"]);
    let lines = exchange(&mut sim, session, "up_gr 82 1 701");
    assert!(has(&lines, "say 1 1 11 Upgrade failed!"), "{lines:?}");
    assert!(!has(&lines, "say 1 1 11 Major failure!"), "{lines:?}");
    assert_eq!(tattoo(&sim).map(|t| t.level), Some(0));

    audit_clean(&sim);
}

/// Council P7B U17: with the limited fortune scroll spent and the other still held, the carving window stays open.
#[test]
fn the_carving_window_stays_while_any_fortune_scroll_is_left() {
    let mut items = rune_items();
    items.push((MAIN(10), item(36, 1263, 1)));
    items.push((WEAPON, item(1, 1, 1)));
    let (mut sim, session) = entered(50_000, items);
    force(&mut sim, &["success", "0"]);
    let lines = exchange(&mut sim, session, "up_gr 86 1 0 0");
    assert!(has(&lines, "ru_suc "), "{lines:?}");
    assert!(at(&sim, MAIN(10)).is_none(), "the limited copy is spent first");
    assert_eq!(amount(&sim, MAIN(5)), 2);
    assert!(has(&lines, "shop_end 1"), "{lines:?}");
    audit_clean(&sim);
}

/// Council P7B U17: a shell of main weapon lines only put on a secondary weapon leaves it without a shell, not with
/// an empty one.
#[test]
fn a_main_weapon_shell_on_a_secondary_weapon_leaves_no_shell() {
    let mut weapon = item(2, 8, 1);
    weapon.rarity = Rarity::new(1).unwrap();
    let mut identified = shell(1, 1);
    identified.lines = Some(Box::new(Lines {
        shell: Some(ShellLines::new(
            1,
            Box::new([ShellLine {
                grade: content::ShellGrade::C,
                option: ShellOptionId::new(31),
                value: 3,
                weight: 0,
            }]),
        )),
        ..Lines::default()
    }));
    let (mut sim, session) = entered(0, vec![(WEAPON, weapon), (SHELL, identified)]);
    exchange(&mut sim, session, "u_i 1 1 0 1 1 1 0 0");
    assert!(at(&sim, SHELL).is_none(), "the shell is spent");
    let weapon = at(&sim, WEAPON).expect("the weapon");
    assert_eq!(weapon.lines.as_deref().and_then(|l| l.shell.as_ref()), None);
    audit_clean(&sim);
}

/// Council P7B U2: while saving fails, nothing the learned tattoo causes reaches the player (the skill window, the
/// stats): it comes with the answer once the retry is stored.
#[test]
fn what_a_tattoo_causes_waits_with_the_held_answer() {
    let (mut sim, session) = entered(100_000, tattoo_items());
    sim.store_mut().fail_next(1);
    force(&mut sim, &["1"]);
    let lines = exchange(&mut sim, session, "up_gr 81 1 5");
    assert!(
        lines
            .iter()
            .all(|line| line.starts_with("say 1 1 11 Saving is delayed")),
        "only the delay is told: {lines:?}"
    );
    sim.advance(10_000).expect("the shard runs");
    let lines = sim.received(session).expect("the session is open");
    let at = |prefix: &str| lines.iter().position(|line| line.starts_with(prefix));
    let (said, skills) = (at("say 1 1 12 Applied the"), at("ski "));
    assert!(said.is_some() && skills.is_some() && said < skills, "{lines:?}");
    assert!(!me(&sim).is_holding());
    audit_clean(&sim);
}

/// `item` with 16 shell lines, C, of option 1 and 9 in turn, the weights 0 (the most a shell draws).
fn sixteen_lines(mut item: ItemInstance) -> ItemInstance {
    let lines: Vec<ShellLine> = (0..16)
        .map(|index| ShellLine {
            grade: content::ShellGrade::C,
            option: ShellOptionId::new(if index % 2 == 0 { 1 } else { 9 }),
            value: 4000 + index,
            weight: 0,
        })
        .collect();
    item.lines = Some(Box::new(Lines {
        shell: Some(ShellLines::new(1, lines.into_boxed_slice())),
        ..Lines::default()
    }));
    item
}

/// Council P7B U1: an event's detail of a shell of 16 lines (the shell upgrade's, the shell applied, the solvent's) is
/// a JSON object, so the store takes the save and the answer is released.
#[test]
fn the_largest_shell_details_are_json_and_stored() {
    let mut detail = system_upgrades::attempt::Detail::new();
    let long = "x".repeat(3 * system_upgrades::attempt::Detail::CAPACITY);
    let _ = core::fmt::Write::write_str(&mut detail, "{\"a\":\"");
    let _ = core::fmt::Write::write_str(&mut detail, &long);
    detail.push('"');
    detail.push('}');
    assert_eq!(detail.as_str(), format!("{{\"a\":\"{long}\"}}"), "nothing cut");

    let mut items = upgrade_materials();
    items.push((WEAPON, sixteen_lines(item(1, 65, 1))));
    let (mut sim, session) = entered(10_000, items);
    force(&mut sim, &["success", "0"]);
    let lines = exchange(&mut sim, session, "up_gr 104 0 0 0");
    assert!(has(&lines, "msg 0 Shell upgrade succeeded."), "{lines:?}");
    assert!(!me(&sim).is_holding(), "the shell upgrade's save is stored");
    // The solvent.
    let lines = exchange(&mut sim, session, &use_on(1, 8, 0));
    assert!(has(&lines, "msg 0 Shell option downgraded."), "{lines:?}");
    assert!(!me(&sim).is_holding(), "the solvent's save is stored");
    audit_clean(&sim);

    // A shell of 16 lines applied.
    let mut weapon = item(2, 1, 1);
    weapon.rarity = Rarity::new(1).unwrap();
    let mut identified = shell(1, 1);
    identified.lines = sixteen_lines(item(0, 1, 1)).lines;
    let (mut sim, session) = entered(0, vec![(WEAPON, weapon), (SHELL, identified)]);
    let lines = exchange(&mut sim, session, "u_i 1 1 0 1 1 1 0 0");
    assert!(has(&lines, "msg 0 Shell options have been added."), "{lines:?}");
    assert!(!me(&sim).is_holding(), "the applied shell's save is stored");
    audit_clean(&sim);
}

/// Council P7B U13: a ruin without a last raised line (`last` empty, as after a solvent or an older shell) lowers
/// another weighted line instead of nothing; a ruin of a shell without any weight lowers nothing and is told as a
/// failure, not a ruin.
#[test]
fn a_ruin_lowers_a_weighted_line_even_without_a_last_raised_one() {
    let mut items = upgrade_materials();
    items.push((WEAPON, shelled(item(1, 65, 1), [1, 0])));
    let (mut sim, session) = entered(10_000, items);
    force(&mut sim, &["downgrade"]);
    let lines = exchange(&mut sim, session, "up_gr 104 0 0 0");
    assert!(
        has(&lines, "msg 0 Shell upgrade failed and the item was ruined."),
        "{lines:?}"
    );
    assert_eq!(weights(&sim, WEAPON), [0, 0], "the weighted line lowered");
    force(&mut sim, &["downgrade"]);
    let lines = exchange(&mut sim, session, "up_gr 104 0 0 0");
    assert!(has(&lines, "msg 0 Shell upgrade failed."), "{lines:?}");
    assert!(
        !has(&lines, "msg 0 Shell upgrade failed and the item was ruined."),
        "{lines:?}"
    );
    audit_clean(&sim);
}
