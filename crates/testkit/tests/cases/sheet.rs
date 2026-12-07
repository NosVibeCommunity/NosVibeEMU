//! The stat sheet's rebuild (`docs/spec/stats/sheet.md` §7): no allocation once warm and its time, on full synthetic
//! gear worn through a real inventory; and, when the machine has the full content (`NOSVIBE_FULL_CONTENT`), the sheets
//! of a few geared characters of every class are sane and every contribution has a text, and the level-1 table of
//! `docs/spec/world/entry.md` comes out of its class constants. The test binary installs the counting allocator
//! (`tests/main.rs`).

use content::{Content, Lang, ShellGrade};
use ids::{CellonOptionId, Class, EquipSlot, ItemInstanceId, ItemVnum, Rarity, RuneId, ShellOptionId, SkillVnum};
use rules::stats::{Holder, StatSheet, explain, window};
use std::path::PathBuf;
use std::time::Instant;
use testkit::harness::synthetic_content;
use world::items::{
    CellonLine, Inventory, ItemInstance, ItemPlace, Lines, RarityBonus, RuneLine, RuneLines, ShellLine, ShellLines,
    Tattoo,
};

/// Allocations of the calling thread while `run` runs.
fn allocations(run: impl FnOnce()) -> u64 {
    assert!(
        telemetry::installed(),
        "the test binary installs the counting allocator"
    );
    let before = telemetry::thread_counters();
    run();
    telemetry::thread_counters().since(before).allocations
}

/// A worn item of the inventory.
fn wear(inventory: &mut Inventory, slot: EquipSlot, vnum: u32, configure: impl FnOnce(&mut ItemInstance)) {
    let id = ItemInstanceId::new(u64::from(slot.code()) + 1);
    let mut item = ItemInstance::new(id, ItemVnum::new(vnum), 1);
    configure(&mut item);
    inventory.insert(ItemPlace::Worn(slot), item).unwrap();
}

/// Every source kind of the synthetic content: both weapons with rarity, upgrade, shell and rune lines, armour with a
/// shell line, a hat, a ring with cellons, a fairy with its rate, a specialist card, two tattoos.
pub(crate) fn synthetic_gear() -> Inventory {
    let mut inventory = Inventory::new();
    wear(&mut inventory, EquipSlot::MainWeapon, 1, |item| {
        item.rarity = Rarity::new(5).unwrap();
        item.upgrade = 7;
        item.bonus = RarityBonus {
            min_damage: 12,
            max_damage: 12,
            hit_rate: 4,
            ..RarityBonus::NONE
        };
        item.lines = Some(Box::new(Lines {
            shell: Some(ShellLines {
                level: 50,
                lines: Box::new([
                    ShellLine {
                        grade: ShellGrade::C,
                        option: ShellOptionId::new(1),
                        value: 90,
                        weight: 0,
                    },
                    ShellLine {
                        grade: ShellGrade::C,
                        option: ShellOptionId::new(9),
                        value: 9,
                        weight: 0,
                    },
                ]),
                last: None,
                solvent_used: false,
            }),
            runes: Some(RuneLines {
                level: 3,
                lines: Box::new([
                    RuneLine {
                        rune: RuneId::new(1),
                        tier: 2,
                    },
                    RuneLine {
                        rune: RuneId::new(2),
                        tier: 1,
                    },
                ]),
                ruined: false,
                solvent_used: false,
            }),
            ..Lines::default()
        }));
    });
    wear(&mut inventory, EquipSlot::SecondaryWeapon, 8, |item| item.upgrade = 3);
    wear(&mut inventory, EquipSlot::Armor, 12, |item| {
        item.upgrade = 5;
        item.lines = Some(Box::new(Lines {
            shell: Some(ShellLines {
                level: 50,
                lines: Box::new([ShellLine {
                    grade: ShellGrade::C,
                    option: ShellOptionId::new(51),
                    value: 60,
                    weight: 0,
                }]),
                last: None,
                solvent_used: false,
            }),
            ..Lines::default()
        }));
    });
    wear(&mut inventory, EquipSlot::Hat, 20, |_| {});
    wear(&mut inventory, EquipSlot::Ring, 30, |item| {
        item.lines = Some(Box::new(Lines {
            cellons: Box::new([
                CellonLine {
                    option: CellonOptionId::new(0),
                    value: 90,
                },
                CellonLine {
                    option: CellonOptionId::new(1),
                    value: 120,
                },
                CellonLine {
                    option: CellonOptionId::new(4),
                    value: 5,
                },
            ]),
            ..Lines::default()
        }));
    });
    wear(&mut inventory, EquipSlot::Fairy, 40, |item| {
        item.lines = Some(Box::new(Lines {
            fairy_rate: Some(12),
            ..Lines::default()
        }));
    });
    wear(&mut inventory, EquipSlot::Specialist, 50, |_| {});
    inventory.set_tattoo(
        0,
        Some(Tattoo {
            skill: SkillVnum::new(700),
            level: 4,
        }),
    );
    inventory.set_tattoo(
        1,
        Some(Tattoo {
            skill: SkillVnum::new(702),
            level: 2,
        }),
    );
    inventory
}

/// Plan D62 and D71 (`stat_recompute_allocations`: 0): once its buffers have grown to the gear, a rebuild allocates
/// nothing. Its time is printed (`stat_recompute_ns`; the gate is task 4.7's, in the budgets).
#[test]
fn a_sheet_rebuild_allocates_nothing_once_warm() {
    let content = synthetic_content();
    let inventory = synthetic_gear();
    let holder = Holder {
        class: Class::Swordsman,
        level: 50,
    };
    let mut sheet = StatSheet::new();
    sheet.rebuild(holder, &inventory, &*content);
    let contributions = sheet.contributions().len();
    assert!(contributions >= 30, "every source contributes: {contributions}");
    let warm = window(&sheet);
    let rounds = 2_000u32;
    let allocated = allocations(|| {
        for _ in 0..rounds {
            sheet.rebuild(holder, &inventory, &*content);
        }
    });
    assert_eq!(allocated, 0, "allocations in {rounds} warm rebuilds");
    assert_eq!(window(&sheet), warm);
    let started = Instant::now();
    for _ in 0..rounds {
        sheet.rebuild(holder, &inventory, &*content);
    }
    let per_rebuild = started.elapsed().as_nanos() / u128::from(rounds);
    println!(
        "stat_recompute: {per_rebuild} ns per rebuild, {contributions} contributions, {} bytes inline, {} heap bytes \
         (this build's profile)",
        size_of::<StatSheet>(),
        sheet.heap_bytes()
    );
}

/// The full content's checkout, when the machine has one (`xtask::measure::FULL_CONTENT_ENV`).
fn full_content() -> Option<Content> {
    let dir = std::env::var_os("NOSVIBE_FULL_CONTENT").filter(|dir| !dir.is_empty())?;
    Some(content::load(&PathBuf::from(dir)).unwrap_or_else(|e| panic!("the full content: {e}")))
}

/// The highest-level item of a slot a class may wear at a level (not heroic).
fn best(content: &Content, class: Class, slot: EquipSlot, level: u8) -> Option<ItemVnum> {
    content
        .items()
        .iter()
        .filter(|def| {
            let stats = def.stats();
            stats.slot == Some(slot)
                && !stats.heroic
                && stats.level <= level
                && (stats.classes.is_empty() || stats.classes.contains(&class))
        })
        .max_by_key(|def| (def.stats().level, def.id()))
        .map(content::ItemDef::id)
}

/// A character of `class` at `level` in the best gear of the full content, with shell lines (the first options of
/// each side, at the top of their first range), carved runes, cellons and two tattoos.
fn geared(content: &Content, class: Class, level: u8) -> Inventory {
    let mut inventory = Inventory::new();
    let shells = |armor: bool, count: usize| -> Box<[ShellLine]> {
        content
            .shells()
            .options()
            .iter()
            .filter(|option| option.armor == armor)
            .filter_map(|option| Some((option.id, *option.ranges.first()?)))
            .take(count)
            .map(|(option, (grade, [_, value]))| ShellLine {
                grade,
                option,
                value,
                weight: 0,
            })
            .collect()
    };
    let runes = |armor: bool| -> Box<[RuneLine]> {
        content
            .runes()
            .runes()
            .iter()
            .filter(|rune| rune.armor == armor && rune.wand != Some(true))
            .take(3)
            .map(|rune| RuneLine { rune: rune.id, tier: 1 })
            .collect()
    };
    for slot in [
        EquipSlot::MainWeapon,
        EquipSlot::SecondaryWeapon,
        EquipSlot::Armor,
        EquipSlot::Hat,
        EquipSlot::Gloves,
        EquipSlot::Boots,
        EquipSlot::Necklace,
        EquipSlot::Ring,
        EquipSlot::Bracelet,
        EquipSlot::Mask,
        EquipSlot::Fairy,
        EquipSlot::CostumeSuit,
        EquipSlot::Wings,
    ] {
        let Some(vnum) = best(content, class, slot, level) else {
            continue;
        };
        wear(&mut inventory, slot, vnum.get(), |item| {
            let armor = slot == EquipSlot::Armor;
            if matches!(
                slot,
                EquipSlot::MainWeapon | EquipSlot::SecondaryWeapon | EquipSlot::Armor
            ) {
                item.upgrade = 7;
                item.lines = Some(Box::new(Lines {
                    shell: Some(ShellLines {
                        level: u16::from(level),
                        lines: shells(armor, if armor { 3 } else { 4 }),
                        last: None,
                        solvent_used: false,
                    }),
                    runes: Some(RuneLines {
                        level: 3,
                        lines: runes(armor),
                        ruined: false,
                        solvent_used: false,
                    }),
                    ..Lines::default()
                }));
            } else if matches!(slot, EquipSlot::Necklace | EquipSlot::Ring | EquipSlot::Bracelet) {
                let cellons = content
                    .cellons()
                    .options()
                    .iter()
                    .filter_map(|option| {
                        Some(CellonLine {
                            option: option.id,
                            value: option.ranges.first()?[1],
                        })
                    })
                    .take(2)
                    .collect();
                item.lines = Some(Box::new(Lines {
                    cellons,
                    ..Lines::default()
                }));
            }
        });
    }
    for (index, design) in content.tattoos().designs().iter().take(2).enumerate() {
        if let Some(&skill) = design.skills.first() {
            inventory.set_tattoo(index, Some(Tattoo { skill, level: 5 }));
        }
    }
    inventory
}

/// Nightly, on the full content: the sheets of geared characters of every class at levels 1, 50 and 99 are sane
/// (damage ranges in order, positive defences and maxima, speed within the client's range), stay within the
/// planned size, and every contribution has a text in English and German.
#[test]
fn geared_characters_of_the_full_content_have_sane_sheets() {
    let Some(content) = full_content() else {
        println!("NOSVIBE_FULL_CONTENT is not set: the full-content check did not run");
        return;
    };
    let mut sheet = StatSheet::new();
    for class in [
        Class::Adventurer,
        Class::Swordsman,
        Class::Archer,
        Class::Mage,
        Class::MartialArtist,
    ] {
        for level in [1u8, 50, 99] {
            let inventory = geared(&content, class, level);
            sheet.rebuild(Holder { class, level }, &inventory, &content);
            let w = window(&sheet);
            let label = format!("{class:?} {level}");
            for attack in [w.main, w.secondary] {
                assert!(0 <= attack.min && attack.min <= attack.max, "{label}: {w:?}");
            }
            assert!(
                w.melee_defence > 0 && w.ranged_defence > 0 && w.magic_defence > 0,
                "{label}: {w:?}"
            );
            assert!(
                w.hp_max > 0 && w.mp_max > 0 && (1..=59).contains(&w.speed),
                "{label}: {w:?}"
            );
            assert!(
                sheet.contributions().len() <= 400,
                "{label}: {}",
                sheet.contributions().len()
            );
            let mut ours = 0usize;
            for contribution in sheet.contributions() {
                for lang in [Lang::Uk, Lang::De] {
                    let text = explain(contribution, &content, lang);
                    assert!(!text.text.trim().is_empty(), "{label}: {contribution:?}");
                    ours += usize::from(text.ours && lang == Lang::Uk);
                }
            }
            println!(
                "{label}: {} contributions ({ours} with our text), {} conditional, {} apart, {} procs, {} unknown; \
                 {w:?}",
                sheet.contributions().len(),
                sheet.conditional().len(),
                sheet.apart().len(),
                sheet.procs().len(),
                sheet.unknown().len(),
            );
        }
    }
}

/// The `sc` line of a sheet's window, as `presence` writes it.
fn sc(sheet: &StatSheet) -> String {
    let w = window(sheet);
    let numbers = [
        i32::from(w.main.kind),
        i32::from(w.main.upgrade),
        w.main.min,
        w.main.max,
        w.main.hit,
        w.main.crit_chance,
        w.main.crit_damage,
        i32::from(w.secondary.kind),
        i32::from(w.secondary.upgrade),
        w.secondary.min,
        w.secondary.max,
        w.secondary.hit,
        w.secondary.crit_chance,
        w.secondary.crit_damage,
        i32::from(w.armor_upgrade),
        w.melee_defence,
        w.melee_dodge,
        w.ranged_defence,
        w.ranged_dodge,
        w.magic_defence,
        w.resistances[0],
        w.resistances[1],
        w.resistances[2],
        w.resistances[3],
    ];
    let mut line = String::from("sc");
    for n in numbers {
        line.push_str(&format!(" {n}"));
    }
    line
}

/// Evidence: `docs/spec/world/entry.md` §2, "`sc` before stat sheets" (plan D29): the golden lines of a level-1
/// character of each class with nothing worn. The formula and the full content's `classes.toml` must give them
/// unchanged. A fact of the real class constants, which only the content repository holds (the synthetic ones are
/// invented), so it runs when the machine has the full content.
#[test]
fn the_level_1_table_of_world_entry_comes_out_of_the_full_content() {
    let Some(content) = full_content() else {
        println!("NOSVIBE_FULL_CONTENT is not set: the level-1 table was not checked");
        return;
    };
    let expected = [
        (
            Class::Adventurer,
            "sc 0 0 10 10 10 0 0 1 0 10 10 20 0 0 0 5 10 5 10 5 0 0 0 0",
        ),
        (
            Class::Swordsman,
            "sc 0 0 10 10 25 0 0 1 0 10 10 20 0 0 0 5 10 5 10 5 0 0 0 0",
        ),
        (
            Class::Archer,
            "sc 1 0 60 60 35 0 0 0 0 10 10 25 0 0 0 5 20 5 20 5 0 0 0 0",
        ),
        (
            Class::Mage,
            "sc 2 0 10 10 0 0 0 1 0 10 10 20 0 0 0 5 20 25 10 5 0 0 0 0",
        ),
        (
            Class::MartialArtist,
            "sc 0 0 10 10 10 0 0 0 0 30 30 20 0 0 0 5 30 15 20 5 0 0 0 0",
        ),
    ];
    let mut sheet = StatSheet::new();
    for (class, line) in expected {
        sheet.rebuild(Holder { class, level: 1 }, &Inventory::new(), &content);
        assert_eq!(sc(&sheet), line, "{class:?}");
    }
}
