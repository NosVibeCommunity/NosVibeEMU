//! The inventory's packets in the simulator with the game's systems (`docs/spec/items/`): what entering lists, `wear`,
//! `remove`, `mvi`, `mve`, `b_i` and `eqinfo`, and inert items.

use crate::support::{entered, exchange, gear, hero, item, items_of, login, vnum, worn};
use game_api::items::{ItemEventKind, ItemPlace, Lines, RuneLine, RuneLines, ShellLine, ShellLines};
use ids::{CellonOptionId, CharacterId, EquipSlot, Pocket, Rarity, RuneId, ShellOptionId};
use testkit::sim::{SimConfig, Simulator};

#[test]
fn entering_lists_every_pocket_and_the_equipment() {
    let mut sword = item(1, vnum::SWORD, 1);
    sword.rarity = Rarity::new(7).unwrap();
    sword.upgrade = 13;
    let items = vec![
        (gear(0), item(2, vnum::ARMOR, 1)),
        (gear(3), item(3, vnum::CARD, 1)),
        (ItemPlace::Pocket(Pocket::Main, 0), item(4, vnum::POTION, 5)),
        (ItemPlace::Pocket(Pocket::Etc, 2), item(5, vnum::PEBBLE, 99)),
        (ItemPlace::Pocket(Pocket::Costume, 1), item(6, vnum::SUIT, 1)),
        (worn(EquipSlot::MainWeapon), sword),
        (worn(EquipSlot::Fairy), item(7, vnum::FAIRY, 1)),
    ];
    let mut sim = Simulator::with_game(crate::support::content(), SimConfig::default()).unwrap();
    sim.store_mut().insert(hero(1, items));
    let session = sim.enter(login(1)).unwrap();
    let lines = sim.received(session).unwrap();
    // After the skill list (`ski`, the first slot of the world entry).
    assert_eq!(
        lines[1..9],
        [
            "exts 0 48 48 48 0",
            "sc_p_stc 0 0",
            // A specialist card's line has no rune part.
            "inv 0 0.12.0.0.0.0 3.50.0.0.0",
            "inv 1 0.1001.5.0",
            "inv 2 2.1002.99.0",
            "inv 3",
            "inv 6",
            "inv 7 1.60.0.0.0",
        ]
    );
    assert!(
        lines.contains(&"equip 137 0 0.1.7.13.0.0 10.40.0.0.0.0".to_owned()),
        "{lines:#?}"
    );
    assert!(
        lines.contains(&"eq 1 0 0 0 0 0 -1.-1.1.-1.-1.40.-1.-1.-1.-1.-1 137 00".to_owned()),
        "{lines:#?}"
    );
    // The fairy: fire (1), its 30 %, its look (0 in the synthetic content).
    assert!(lines.contains(&"pairy 1 1 4 1 30 0".to_owned()), "{lines:#?}");
}

#[test]
fn wearing_into_an_empty_slot_empties_the_pocket_slot_then_redraws_the_equipment() {
    let (mut sim, session) = entered(hero(1, vec![(gear(4), item(1, vnum::SWORD, 1))]));
    let lines = exchange(&mut sim, session, "wear 4 0");
    assert_eq!(
        lines,
        [
            "ivn 0 4.0.0.0.0",
            "equip 0 0 0.1.0.0.0.0",
            "eq 1 0 0 0 0 0 -1.-1.1.-1.-1.-1.-1.-1.-1.-1.-1 00 00",
            // The stats system's answer to `Equipped`: the sword's 14-23, hit 17, crit 3 % / 60 % on the main attack.
            "sc 0 0 24 33 27 3 60 1 0 10 10 20 0 0 0 5 10 5 10 5 0 0 0 0",
        ]
    );
    assert_eq!(items_of(&sim, 1), [(worn(EquipSlot::MainWeapon), vnum::SWORD, 1)]);
}

#[test]
fn wearing_over_a_worn_item_swaps_it_into_the_freed_slot() {
    let mut armor = item(2, vnum::ARMOR, 1);
    armor.upgrade = 5;
    let (mut sim, session) = entered(hero(
        1,
        vec![(gear(7), armor), (worn(EquipSlot::Armor), item(1, vnum::ARMOR, 1))],
    ));
    let lines = exchange(&mut sim, session, "wear 7 0");
    assert_eq!(
        lines,
        [
            "equip 0 50 1.12.0.5.0.0",
            "ivn 0 7.12.0.0.0.0",
            "eq 1 0 0 0 0 0 -1.12.-1.-1.-1.-1.-1.-1.-1.-1.-1 00 50",
            // The stats system: the same armour's defences, now at +5 (the upgrade is the window's, the lead Phase 5's).
            "sc 0 0 10 10 10 0 0 1 0 10 10 20 0 0 5 17 16 15 16 13 0 0 0 0",
        ]
    );
    assert_eq!(
        items_of(&sim, 1),
        [(gear(7), vnum::ARMOR, 1), (worn(EquipSlot::Armor), vnum::ARMOR, 1)]
    );
}

#[test]
fn refusals_say_why_or_nothing() {
    let (mut sim, session) = entered(hero(
        1,
        vec![
            (gear(0), item(1, vnum::HUNTER_BOW, 1)),
            (gear(1), item(2, vnum::CROSSBOW, 1)),
            (gear(2), item(3, vnum::POTION, 1)),
            (gear(3), item(4, vnum::GONE, 1)),
        ],
    ));
    assert_eq!(
        exchange(&mut sim, session, "wear 0 0"),
        ["say 1 1 10 You can't wear this item."]
    );
    assert_eq!(
        exchange(&mut sim, session, "wear 1 0"),
        ["say 1 1 10 Your job level is too low!"]
    );
    assert!(
        exchange(&mut sim, session, "wear 2 0").is_empty(),
        "a potion is not worn"
    );
    assert_eq!(
        exchange(&mut sim, session, "wear 3 0"),
        ["say 1 1 10 You can't wear this item."],
        "inert"
    );
    assert!(exchange(&mut sim, session, "wear 9 0").is_empty(), "an empty slot");
    assert!(
        exchange(&mut sim, session, "wear 0 1").is_empty(),
        "a partner's: Phase 7"
    );
    assert_eq!(items_of(&sim, 1).len(), 4, "nothing moved");
}

#[test]
fn a_timed_costume_asks_then_binds_and_logs_it() {
    let (mut sim, session) = entered(hero(1, vec![(gear(2), item(1, vnum::SUIT, 1))]));
    let lines = exchange(&mut sim, session, "wear 2 0");
    assert_eq!(
        lines,
        [
            "qna #wear^2^0^1 Do you want to wear that item? It will bind this item to your character and make it \
          unavailable for trading."
        ]
    );
    assert_eq!(items_of(&sim, 1), [(gear(2), vnum::SUIT, 1)], "nothing worn yet");
    // The answer comes back as the dialog wrote it.
    let lines = exchange(&mut sim, session, "wear^2^0^1");
    assert_eq!(lines[..2], ["ivn 0 2.0.0.0.0", "equip 0 0 13.60.0.0.0.0"]);
    let player = sim.shard(0).unwrap().world().players().next().unwrap().1;
    let suit = player.items().worn_in(EquipSlot::CostumeSuit).unwrap();
    assert_eq!(suit.bound, Some(CharacterId::new(1)));
    let event = &player.items().events()[0].event;
    assert_eq!(event.item, Some(suit.id));
    assert_eq!(
        (event.kind, &*event.source, event.detail.as_deref()),
        (ItemEventKind::Changed, "client wear", Some("{\"bound\":1}"))
    );
}

#[test]
fn taking_off_goes_to_the_first_free_slot_and_a_full_pocket_refuses() {
    let mut items = vec![(worn(EquipSlot::MainWeapon), item(100, vnum::SWORD, 1))];
    items.extend((0..3u8).map(|slot| (gear(slot), item(u64::from(slot) + 1, vnum::ARMOR, 1))));
    let (mut sim, session) = entered(hero(1, items));
    let lines = exchange(&mut sim, session, "remove 0 0");
    assert_eq!(
        lines,
        [
            "equip 0 0",
            "ivn 0 3.1.0.0.0.0",
            "eq 1 0 0 0 0 0 -1.-1.-1.-1.-1.-1.-1.-1.-1.-1.-1 00 00",
            // The stats system's answer to `TakenOff`: the bare main attack again.
            "sc 0 0 10 10 10 0 0 1 0 10 10 20 0 0 0 5 10 5 10 5 0 0 0 0",
        ]
    );
    assert!(
        exchange(&mut sim, session, "remove 0 0").is_empty(),
        "nothing worn there"
    );

    let mut full: Vec<_> = (0..48u8)
        .map(|slot| (gear(slot), item(u64::from(slot) + 1, vnum::ARMOR, 1)))
        .collect();
    full.push((worn(EquipSlot::MainWeapon), item(100, vnum::SWORD, 1)));
    let (mut sim, session) = entered(hero(1, full));
    assert_eq!(
        exchange(&mut sim, session, "remove 0 0"),
        [
            "msg 0 Not enough space in inventory!",
            "say 1 1 10 Not enough space in inventory!"
        ]
    );
    assert!(items_of(&sim, 1).contains(&(worn(EquipSlot::MainWeapon), vnum::SWORD, 1)));
}

#[test]
fn mvi_moves_swaps_splits_and_merges() {
    let main = |slot| ItemPlace::Pocket(Pocket::Main, slot);
    let (mut sim, session) = entered(hero(
        1,
        vec![
            (main(0), item(1, vnum::POTION, 10)),
            (main(1), item(2, vnum::POTION, 4)),
            (gear(0), item(3, vnum::SWORD, 1)),
            (gear(1), item(4, vnum::ARMOR, 1)),
        ],
    ));
    // Part of a stack to a free slot: a new item, numbered from the shard's block.
    assert_eq!(
        exchange(&mut sim, session, "mvi 1 0 3 5"),
        ["ivn 1 0.1001.7.0", "ivn 1 5.1001.3.0"]
    );
    // Onto the same item: it fills that stack; all of it moved, the stack moved from is gone.
    assert_eq!(
        exchange(&mut sim, session, "mvi 1 5 3 1"),
        ["ivn 1 5.0.0.0.0", "ivn 1 1.1001.7.0"]
    );
    // Two different items change places: the slot moved to first.
    assert_eq!(
        exchange(&mut sim, session, "mvi 0 0 1 1"),
        ["ivn 0 1.1.0.0.0.0", "ivn 0 0.12.0.0.0.0"]
    );
    // All of an item to a free slot.
    assert_eq!(
        exchange(&mut sim, session, "mvi 0 1 1 9"),
        ["ivn 0 1.0.0.0.0", "ivn 0 9.1.0.0.0.0"]
    );
    for refused in [
        "mvi 1 0 0 3",
        "mvi 1 0 99 3",
        "mvi 1 0 1 0",
        "mvi 1 0 1 48",
        "mvi 3 0 1 1",
        "mvi 1 7 1 2",
    ] {
        assert!(exchange(&mut sim, session, refused).is_empty(), "{refused}");
    }
    assert_eq!(
        items_of(&sim, 1),
        [
            (gear(0), vnum::ARMOR, 1),
            (gear(9), vnum::SWORD, 1),
            (main(0), vnum::POTION, 7),
            (main(1), vnum::POTION, 7),
        ]
    );
    let player = sim.shard(0).unwrap().world().players().next().unwrap().1;
    let logged: Vec<_> = player
        .items()
        .events()
        .iter()
        .map(|pending| (pending.event.kind, &*pending.event.source))
        .collect();
    assert_eq!(
        logged,
        [
            (ItemEventKind::Created, "client mvi"),
            (ItemEventKind::Destroyed, "client mvi")
        ]
    );
}

#[test]
fn mve_moves_cards_and_fashion_to_their_own_pockets() {
    let (mut sim, session) = entered(hero(
        1,
        vec![
            (gear(0), item(1, vnum::CARD, 1)),
            (gear(1), item(2, vnum::SUIT, 1)),
            (gear(2), item(3, vnum::SWORD, 1)),
        ],
    ));
    assert_eq!(
        exchange(&mut sim, session, "mve 0 0 6 4"),
        ["ivn 0 0.0.0.0.0", "ivn 6 4.50.0.0.0"]
    );
    assert_eq!(
        exchange(&mut sim, session, "mve 0 1 7 0"),
        ["ivn 0 1.0.0.0.0", "ivn 7 0.60.0.0.0"]
    );
    // A sword moves between none of them; a card does not go among the costumes.
    assert!(exchange(&mut sim, session, "mve 0 2 6 0").is_empty());
    assert!(exchange(&mut sim, session, "mve 6 4 7 1").is_empty());
    // Back to the equipment pocket.
    // On `ivn` a card's equipment line has all six parts.
    assert_eq!(
        exchange(&mut sim, session, "mve 6 4 0 5"),
        ["ivn 6 4.0.0.0.0", "ivn 0 5.50.0.0.0.0"]
    );
}

#[test]
fn b_i_asks_twice_then_destroys_and_logs_it() {
    let (mut sim, session) = entered(hero(
        1,
        vec![(ItemPlace::Pocket(Pocket::Etc, 3), item(9, vnum::PEBBLE, 20))],
    ));
    assert_eq!(
        exchange(&mut sim, session, "b_i 2 3"),
        ["dlg #b_i^2^3^1 #b_i^0^0^5 Do you want to delete this item?"]
    );
    assert_eq!(
        exchange(&mut sim, session, "b_i^2^3^1"),
        [
            "dlg #b_i^2^3^2 #b_i^2^3^5 Are you sure you want to delete this item? This action cannot be undone and the \
          item will be lost forever."
        ]
    );
    assert!(exchange(&mut sim, session, "b_i^2^3^5").is_empty(), "no");
    assert_eq!(exchange(&mut sim, session, "b_i^2^3^2"), ["ivn 2 3.0.0.0.0"]);
    assert!(items_of(&sim, 1).is_empty());
    let player = sim.shard(0).unwrap().world().players().next().unwrap().1;
    let event = &player.items().events()[0].event;
    assert_eq!(
        (event.kind, event.amount, &*event.source),
        (ItemEventKind::Destroyed, 20, "client b_i")
    );
    assert!(
        exchange(&mut sim, session, "b_i 2 3").is_empty(),
        "nothing there any more"
    );
}

#[test]
fn eqinfo_answers_the_form_of_each_kind() {
    let mut sword = item(1, vnum::SWORD, 1);
    sword.rarity = Rarity::new(7).unwrap();
    sword.upgrade = 13;
    sword.bonus.min_damage = 32;
    sword.bonus.max_damage = 32;
    sword.bonus.hit_rate = 10;
    sword.lines = Some(Box::new(Lines {
        shell: Some(ShellLines {
            level: 85,
            lines: Box::new([
                ShellLine {
                    grade: content::ShellGrade::B,
                    option: ShellOptionId::new(1),
                    value: 130,
                    weight: 0,
                },
                ShellLine {
                    grade: content::ShellGrade::S,
                    option: ShellOptionId::new(9),
                    value: 15,
                    weight: 0,
                },
            ]),
            last: None,
            solvent_used: false,
        }),
        runes: Some(RuneLines {
            level: 2,
            lines: Box::new([RuneLine {
                rune: RuneId::new(1),
                tier: 2,
            }]),
            ruined: false,
            solvent_used: false,
        }),
        ..Lines::default()
    }));
    // Review R1-8: a shell on its own (item 1100) answers `e_info 9` with its lines.
    let mut shell = item(11, ids::ItemVnum::new(1100), 1);
    shell.rarity = Rarity::new(7).unwrap();
    shell.upgrade = 85;
    shell.lines.clone_from(&sword.lines);
    if let Some(lines) = shell.lines.as_deref_mut() {
        lines.runes = None;
    }
    let mut ring = item(3, vnum::RING, 1);
    ring.lines = Some(Box::new(Lines {
        cellons: Box::new([game_api::items::CellonLine {
            option: CellonOptionId::new(0),
            value: 250,
        }]),
        ..Lines::default()
    }));
    let (mut sim, session) = entered(hero(
        1,
        vec![
            (worn(EquipSlot::MainWeapon), sword),
            (gear(0), item(2, vnum::ARMOR, 1)),
            (gear(1), ring),
            (gear(2), item(4, vnum::FAIRY, 1)),
            (gear(3), item(5, vnum::SUIT, 1)),
            (gear(4), item(6, vnum::GLOVES, 1)),
            (gear(5), item(7, vnum::AMULET, 1)),
            (gear(6), item(8, vnum::HUNTER_BOW, 1)),
            (gear(7), item(10, vnum::GONE, 1)),
            (gear(8), shell),
            (ItemPlace::Pocket(Pocket::Specialist, 0), item(9, vnum::CARD, 1)),
        ],
    ));
    // The sword: 14–23 + 32, hit 17 + 10, crit 3 % +60 %, price 55; a B line and an S line, each with its own rank
    // (Y4); rune 1 (BCard 3, sub-type 1 in the content: `3.0` on the wire, Y3) at its second tier.
    assert_eq!(
        exchange(&mut sim, session, "eqinfo 0 0"),
        ["e_info 0 1 7 13 0 1 46 55 27 3 60 0 0 55 -1 0 0 2 0 2.1.130 4.9.15 2 0 1 3.0.52.0.2 0"]
    );
    assert_eq!(
        exchange(&mut sim, session, "eqinfo 1 0"),
        ["e_info 2 12 0 0 0 0 12 10 8 6 80 -1 0 0 0 0 0 0 0 0"]
    );
    assert_eq!(
        exchange(&mut sim, session, "eqinfo 1 1"),
        ["e_info 4 30 10 3 2 1 0 0 3 250"]
    );
    // A fairy of 70 % may be traded while not bound (`1`).
    assert_eq!(
        exchange(&mut sim, session, "eqinfo 1 2"),
        ["e_info 4 40 1 30 0 0 0 1 0 0 0 0 0 0"]
    );
    assert_eq!(
        exchange(&mut sim, session, "eqinfo 1 3"),
        ["e_info 2 60 0 0 0 0 0 0 0 0 500 -1 1 720 0"]
    );
    assert_eq!(
        exchange(&mut sim, session, "eqinfo 1 4"),
        ["e_info 3 62 0 3 3 3 0 5 0 0 2 40 0 0 -1"]
    );
    assert_eq!(exchange(&mut sim, session, "eqinfo 1 5"), ["e_info 4 69 0 3 0 0 0"]);
    // An archer's bow is the ranged form.
    assert!(exchange(&mut sim, session, "eqinfo 1 6")[0].starts_with("e_info 1 67 "));
    // `slinfo` shows the card's item morph (1), not `specialist.morph`; at level 1: the 100 experience it needs, its
    // skills but the basic attack that card level 1 opens (the dash 303; 301 opens at 4), its transport number (its
    // instance), no free points, the levels its spent points buy (reference server: `slinfo` generation;
    // `docs/spec/items/packets.md` §3.2, `docs/spec/specialists/cards.md` §2).
    assert_eq!(
        exchange(&mut sim, session, "eqinfo 10 0"),
        [
            "slinfo 0 50 1 1 10 0 0 2 0 0 0 0 0 5 5 0 0 3 0 100 303 100009 0 0 0 0 0 0 -1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0"
        ]
    );
    assert!(
        exchange(&mut sim, session, "eqinfo 1 7").is_empty(),
        "an inert item answers nothing"
    );
    assert_eq!(
        exchange(&mut sim, session, "eqinfo 1 8"),
        ["e_info 9 1100 85 7 0 2 2.1.130 4.9.15"],
        "a shell: its upgrade, rarity, price, then its lines as on a weapon"
    );
    assert!(exchange(&mut sim, session, "eqinfo 1 9").is_empty(), "an empty slot");
    assert!(
        exchange(&mut sim, session, "eqinfo 2 1").is_empty(),
        "an NPC's shop: a later phase"
    );
}

#[test]
fn an_inert_item_is_listed_moved_taken_off_and_destroyed() {
    let (mut sim, session) = entered(hero(
        1,
        vec![
            (worn(EquipSlot::Hat), item(1, vnum::GONE, 1)),
            (gear(0), item(2, vnum::GONE, 1)),
        ],
    ));
    assert_eq!(
        exchange(&mut sim, session, "mvi 0 0 1 4"),
        ["ivn 0 0.0.0.0.0", "ivn 0 4.999.0.0.0.0"]
    );
    // Its pocket is unknown: the equipment pocket.
    let lines = exchange(&mut sim, session, "remove 2 0");
    assert_eq!(lines[..2], ["equip 0 0", "ivn 0 0.999.0.0.0.0"]);
    exchange(&mut sim, session, "b_i 0 4");
    exchange(&mut sim, session, "b_i 0 4 1");
    assert_eq!(exchange(&mut sim, session, "b_i 0 4 2"), ["ivn 0 4.0.0.0.0"]);
    assert_eq!(items_of(&sim, 1), [(gear(0), vnum::GONE, 1)]);
}

#[test]
fn others_see_the_new_look_and_the_fairy() {
    let mut sim = Simulator::with_game(crate::support::content(), SimConfig::default()).unwrap();
    sim.store_mut().insert(hero(
        1,
        vec![(gear(0), item(1, vnum::FAIRY, 1)), (gear(1), item(2, vnum::HAT, 1))],
    ));
    sim.store_mut().insert(hero(2, Vec::new()));
    let a = sim.enter(login(1)).unwrap();
    let b = sim.enter(login(2)).unwrap();
    sim.received(a).unwrap();
    sim.received(b).unwrap();
    exchange(&mut sim, a, "wear 0 0");
    assert_eq!(
        sim.received(b).unwrap(),
        [
            "eq 1 0 0 0 0 0 -1.-1.-1.-1.-1.40.-1.-1.-1.-1.-1 00 00",
            "pairy 1 1 4 1 30 0",
        ]
    );
    exchange(&mut sim, a, "wear 1 0");
    assert_eq!(
        sim.received(b).unwrap(),
        ["eq 1 0 0 0 0 0 20.-1.-1.-1.-1.40.-1.-1.-1.-1.-1 00 00"]
    );
    // A newcomer draws both.
    sim.store_mut().insert(hero(3, Vec::new()));
    let c = sim.enter(login(3)).unwrap();
    let lines = sim.received(c).unwrap();
    let seen = lines.iter().find(|line| line.starts_with("in 1 Hero1 ")).unwrap();
    assert!(
        seen.contains(" 20.-1.-1.-1.-1.40.-1.-1.-1.-1.-1 100 100 0 -1 4 1 0 0 "),
        "{seen}"
    );
}
