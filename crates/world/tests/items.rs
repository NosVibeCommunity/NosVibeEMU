//! The inventory's moves (`docs/spec/items/instances.md` §3) and the shard's item numbers (D66).

use crate::support::player;
use ids::{EquipSlot, ItemInstanceId, ItemVnum, Pocket, Rarity, SkillVnum};
use proto::Codepage;
use world::items::{
    Added, IdRun, Inventory, ItemEvent, ItemEventKind, ItemIds, ItemInstance, ItemPlace, ItemsSnapshot, Lines, Merged,
    MoveError, Moved, POCKET_SLOTS, PlaceError, Tattoo,
};
use world::{GameTime, World};

const SWORD: ItemVnum = ItemVnum::new(1);
const BOW: ItemVnum = ItemVnum::new(8);
const POTION: ItemVnum = ItemVnum::new(2024);

fn item(id: u64, vnum: ItemVnum, amount: u16) -> ItemInstance {
    ItemInstance::new(ItemInstanceId::new(id), vnum, amount)
}

fn equipment(slot: u8) -> ItemPlace {
    ItemPlace::Pocket(Pocket::Equipment, slot)
}

fn etc(slot: u8) -> ItemPlace {
    ItemPlace::Pocket(Pocket::Etc, slot)
}

fn ids(inventory: &Inventory) -> Vec<(ItemPlace, u64, u16)> {
    inventory
        .items()
        .map(|(place, item)| (place, item.id.get(), item.amount))
        .collect()
}

#[test]
fn items_are_kept_in_place_order() {
    let mut inventory = Inventory::new();
    inventory
        .insert(ItemPlace::Worn(EquipSlot::Armor), item(1, SWORD, 1))
        .unwrap();
    inventory.insert(etc(3), item(2, POTION, 5)).unwrap();
    inventory.insert(equipment(7), item(3, BOW, 1)).unwrap();
    inventory
        .insert(ItemPlace::Worn(EquipSlot::MainWeapon), item(4, SWORD, 1))
        .unwrap();
    assert_eq!(
        ids(&inventory),
        [
            (equipment(7), 3, 1),
            (etc(3), 2, 5),
            (ItemPlace::Worn(EquipSlot::MainWeapon), 4, 1),
            (ItemPlace::Worn(EquipSlot::Armor), 1, 1),
        ]
    );
    assert_eq!(
        inventory.worn().map(|(slot, _)| slot).collect::<Vec<_>>(),
        [EquipSlot::MainWeapon, EquipSlot::Armor]
    );
    assert_eq!(inventory.find(ItemInstanceId::new(2)), Some(etc(3)));
}

#[test]
fn an_insert_refuses_a_taken_place_a_known_number_a_missing_slot_and_no_amount() {
    let mut inventory = Inventory::new();
    inventory.insert(etc(0), item(1, POTION, 1)).unwrap();
    assert_eq!(inventory.insert(etc(0), item(2, POTION, 1)), Err(PlaceError::Taken));
    assert_eq!(
        inventory.insert(etc(1), item(1, POTION, 1)),
        Err(PlaceError::DuplicateId)
    );
    assert_eq!(
        inventory.insert(etc(POCKET_SLOTS), item(3, POTION, 1)),
        Err(PlaceError::NoSuchPlace)
    );
    assert_eq!(inventory.insert(etc(1), item(4, POTION, 0)), Err(PlaceError::NoAmount));
    assert_eq!(inventory.len(), 1);
}

#[test]
fn a_move_to_a_free_place_moves_and_to_a_taken_one_swaps() {
    let mut inventory = Inventory::new();
    inventory.insert(equipment(0), item(1, SWORD, 1)).unwrap();
    inventory.insert(equipment(1), item(2, BOW, 1)).unwrap();
    assert_eq!(inventory.move_item(equipment(0), equipment(9)), Ok(Moved::Moved));
    assert_eq!(ids(&inventory), [(equipment(1), 2, 1), (equipment(9), 1, 1)]);
    assert_eq!(inventory.move_item(equipment(9), equipment(1)), Ok(Moved::Swapped));
    assert_eq!(ids(&inventory), [(equipment(1), 1, 1), (equipment(9), 2, 1)]);
    assert_eq!(inventory.move_item(equipment(5), equipment(1)), Err(MoveError::Empty));
    assert_eq!(
        inventory.move_item(equipment(1), equipment(1)),
        Err(MoveError::SamePlace)
    );
    assert_eq!(
        inventory.move_item(equipment(1), equipment(48)),
        Err(MoveError::NoSuchPlace)
    );
}

#[test]
fn wearing_swaps_the_worn_item_into_the_freed_slot_and_taking_off_finds_the_first_free_one() {
    // Source: reference server, its wear handler (the item worn before goes where the new one was).
    let mut inventory = Inventory::new();
    inventory
        .insert(ItemPlace::Worn(EquipSlot::MainWeapon), item(1, SWORD, 1))
        .unwrap();
    inventory.insert(equipment(0), item(9, POTION, 1)).unwrap();
    inventory.insert(equipment(4), item(2, SWORD, 1)).unwrap();
    assert_eq!(
        inventory.move_item(equipment(4), ItemPlace::Worn(EquipSlot::MainWeapon)),
        Ok(Moved::Swapped)
    );
    assert_eq!(inventory.worn_in(EquipSlot::MainWeapon).map(|i| i.id.get()), Some(2));
    assert_eq!(inventory.get(equipment(4)).map(|i| i.id.get()), Some(1));

    assert_eq!(inventory.take_off(EquipSlot::MainWeapon, Pocket::Equipment), Ok(1));
    assert_eq!(inventory.get(equipment(1)).map(|i| i.id.get()), Some(2));
    assert_eq!(
        inventory.take_off(EquipSlot::MainWeapon, Pocket::Equipment),
        Err(MoveError::Empty)
    );
}

#[test]
fn taking_off_into_a_full_pocket_changes_nothing() {
    let mut inventory = Inventory::new();
    for slot in 0..POCKET_SLOTS {
        inventory
            .insert(equipment(slot), item(100 + u64::from(slot), BOW, 1))
            .unwrap();
    }
    inventory
        .insert(ItemPlace::Worn(EquipSlot::Armor), item(1, SWORD, 1))
        .unwrap();
    let before = inventory.clone();
    assert_eq!(inventory.first_free(Pocket::Equipment), None);
    assert_eq!(
        inventory.take_off(EquipSlot::Armor, Pocket::Equipment),
        Err(MoveError::Full)
    );
    assert_eq!(ids(&inventory), ids(&before));
}

#[test]
fn add_stacks_onto_the_first_equal_stack_with_room_else_the_first_free_slot() {
    let mut inventory = Inventory::new();
    inventory.insert(etc(0), item(1, POTION, 95)).unwrap();
    inventory.insert(etc(1), item(2, BOW, 1)).unwrap();
    inventory.insert(etc(3), item(3, POTION, 10)).unwrap();
    // 10 do not fit on the first stack (95 + 10 > 99); slot 2 is free and comes before the stack of slot 3.
    assert_eq!(
        inventory.add(item(4, POTION, 10), Pocket::Etc, 99),
        Ok(Added::New { place: etc(2) })
    );
    // 4 fit on the first.
    assert_eq!(
        inventory.add(item(5, POTION, 4), Pocket::Etc, 99),
        Ok(Added::Stacked {
            place: etc(0),
            item: ItemInstanceId::new(1)
        })
    );
    assert_eq!(inventory.get(etc(0)).map(|i| i.amount), Some(99));
    assert_eq!(
        inventory.add(item(6, POTION, 100), Pocket::Etc, 99),
        Err(MoveError::Amount)
    );
    assert_eq!(
        inventory.add(item(6, POTION, 0), Pocket::Etc, 99),
        Err(MoveError::Amount)
    );
}

#[test]
fn only_items_with_the_same_values_and_no_lines_share_a_stack() {
    let plain = item(1, POTION, 1);
    let mut rare = item(2, POTION, 1);
    rare.rarity = Rarity::new(3).unwrap();
    let mut lined = item(3, POTION, 1);
    lined.lines = Some(Box::new(Lines {
        fairy_rate: Some(5),
        ..Lines::default()
    }));
    assert!(plain.stacks_with(&item(9, POTION, 7)));
    assert!(!plain.stacks_with(&rare));
    assert!(!plain.stacks_with(&lined));
    assert!(!plain.stacks_with(&item(9, BOW, 1)));
}

#[test]
fn add_into_a_full_pocket_changes_nothing() {
    let mut inventory = Inventory::new();
    for slot in 0..POCKET_SLOTS {
        inventory
            .insert(etc(slot), item(100 + u64::from(slot), BOW, 1))
            .unwrap();
    }
    assert_eq!(inventory.add(item(1, POTION, 1), Pocket::Etc, 99), Err(MoveError::Full));
    assert_eq!(inventory.len(), usize::from(POCKET_SLOTS));
}

#[test]
fn a_split_makes_a_new_item_with_the_same_values() {
    let mut inventory = Inventory::new();
    let mut stack = item(1, POTION, 10);
    stack.upgrade = 2;
    inventory.insert(etc(0), stack).unwrap();
    inventory.split(etc(0), etc(5), 4, ItemInstanceId::new(7)).unwrap();
    assert_eq!(ids(&inventory), [(etc(0), 1, 6), (etc(5), 7, 4)]);
    assert_eq!(inventory.get(etc(5)).map(|i| i.upgrade), Some(2));
    // All of it, none, onto a taken place, from nothing: refused.
    assert_eq!(
        inventory.split(etc(0), etc(6), 6, ItemInstanceId::new(8)),
        Err(MoveError::Amount)
    );
    assert_eq!(
        inventory.split(etc(0), etc(6), 0, ItemInstanceId::new(8)),
        Err(MoveError::Amount)
    );
    assert_eq!(
        inventory.split(etc(0), etc(5), 1, ItemInstanceId::new(8)),
        Err(MoveError::Taken)
    );
    assert_eq!(
        inventory.split(etc(1), etc(6), 1, ItemInstanceId::new(8)),
        Err(MoveError::Empty)
    );
    assert_eq!(
        inventory.split(etc(0), etc(6), 1, ItemInstanceId::new(7)),
        Err(MoveError::Taken)
    );
}

#[test]
fn a_merge_fills_the_stack_up_to_its_size_and_an_emptied_stack_is_gone() {
    // Source: reference server, its item move (onto the same item: what fits under the stack size moves).
    let mut inventory = Inventory::new();
    inventory.insert(etc(0), item(1, POTION, 8)).unwrap();
    inventory.insert(etc(1), item(2, POTION, 95)).unwrap();
    assert_eq!(
        inventory.merge(etc(0), etc(1), 8, 99),
        Ok(Merged {
            moved: 4,
            emptied: false
        })
    );
    assert_eq!(ids(&inventory), [(etc(0), 1, 4), (etc(1), 2, 99)]);
    assert_eq!(inventory.merge(etc(0), etc(1), 4, 99), Err(MoveError::NotStackable));
    inventory.insert(etc(2), item(3, POTION, 1)).unwrap();
    assert_eq!(
        inventory.merge(etc(0), etc(2), 4, 99),
        Ok(Merged {
            moved: 4,
            emptied: true
        })
    );
    assert_eq!(ids(&inventory), [(etc(1), 2, 99), (etc(2), 3, 5)]);
    assert_eq!(inventory.merge(etc(2), etc(1), 6, 99), Err(MoveError::Amount));
    inventory.insert(etc(3), item(4, BOW, 1)).unwrap();
    assert_eq!(inventory.merge(etc(2), etc(3), 1, 99), Err(MoveError::NotStackable));
}

#[test]
fn every_change_is_marked_for_the_save_and_events_keep_their_key_until_stored() {
    let mut world = World::new();
    let key = world.insert_player(player(1, Codepage::Windows1252)).unwrap();
    fn items(world: &mut World) -> &mut Inventory {
        let key = world.players().next().unwrap().0;
        world.player_mut(key).unwrap().items_mut()
    }
    assert!(!items(&mut world).is_changed());
    items(&mut world).insert(etc(0), item(1, POTION, 1)).unwrap();
    assert!(items(&mut world).is_changed());
    let event = ItemEvent {
        at: GameTime::from_millis(5),
        kind: ItemEventKind::Created,
        item: Some(ItemInstanceId::new(1)),
        vnum: POTION,
        amount: 1,
        source: "start".into(),
        detail: None,
    };
    items(&mut world).log(event.clone());
    let first = world.take_items_snapshot(key, 4).unwrap();
    assert_eq!(first.items.len(), 1);
    assert!(!items(&mut world).is_changed());
    items(&mut world).log(event.clone());
    items(&mut world).log(event);
    let keys = |world: &mut World| items(world).events().iter().map(|e| e.key).collect::<Vec<_>>();
    assert_eq!(keys(&mut world), [Some((4, 0)), None, None]);
    // A second snapshot keys only the new ones, in order, and carries the first again under its key.
    let second = world.take_items_snapshot(key, 5).unwrap();
    assert_eq!(keys(&mut world), [Some((4, 0)), Some((5, 0)), Some((5, 1))]);
    assert_eq!(second.events.len(), 3);
    items(&mut world).set_tattoo(
        1,
        Some(Tattoo {
            skill: SkillVnum::new(700),
            level: 3,
        }),
    );
    assert!(items(&mut world).is_changed());
    items(&mut world).log(ItemEvent {
        at: GameTime::from_millis(9),
        kind: ItemEventKind::Destroyed,
        item: Some(ItemInstanceId::new(1)),
        vnum: POTION,
        amount: 1,
        source: "client b_i".into(),
        detail: None,
    });
    // Stored: what a snapshot carried goes; what was logged since stays.
    world.events_stored(key);
    assert_eq!(keys(&mut world), [None]);
}

#[test]
fn a_restored_inventory_refuses_what_an_insert_would() {
    let stored = |items| ItemsSnapshot {
        items,
        ..ItemsSnapshot::default()
    };
    assert_eq!(
        Inventory::restore(stored(vec![(etc(0), item(1, POTION, 1)), (etc(0), item(2, POTION, 1))])),
        Err(PlaceError::Taken)
    );
    assert_eq!(
        Inventory::restore(stored(vec![(etc(0), item(1, POTION, 1)), (etc(1), item(1, POTION, 1))])),
        Err(PlaceError::DuplicateId)
    );
    assert_eq!(
        Inventory::restore(stored(vec![(etc(48), item(1, POTION, 1))])),
        Err(PlaceError::NoSuchPlace)
    );
    let restored =
        Inventory::restore(stored(vec![(etc(4), item(2, POTION, 1)), (etc(0), item(1, POTION, 1))])).unwrap();
    assert_eq!(ids(&restored), [(etc(0), 1, 1), (etc(4), 2, 1)]);
    assert!(!restored.is_changed());
    assert_eq!(Inventory::restore(restored.snapshot()), Ok(restored));
}

#[test]
fn moves_allocate_nothing() {
    let mut inventory = Inventory::new();
    for slot in 0..10 {
        inventory
            .insert(equipment(slot), item(1 + u64::from(slot), SWORD, 1))
            .unwrap();
    }
    inventory
        .insert(ItemPlace::Worn(EquipSlot::MainWeapon), item(50, SWORD, 1))
        .unwrap();
    let capacity = inventory.heap_bytes();
    inventory
        .move_item(equipment(3), ItemPlace::Worn(EquipSlot::MainWeapon))
        .unwrap();
    inventory.move_item(equipment(0), equipment(40)).unwrap();
    inventory.take_off(EquipSlot::MainWeapon, Pocket::Equipment).unwrap();
    assert_eq!(inventory.heap_bytes(), capacity);
}

#[test]
fn item_numbers_come_from_the_granted_runs_and_a_block_is_asked_for_below_half() {
    let mut ids = ItemIds::new();
    // The first block is the host's to send at the start.
    assert!(ids.is_requested());
    assert!(!ids.wants_block());
    assert_eq!(ids.take(), None);
    ids.grant(&[IdRun { first: 10, count: 2 }, IdRun { first: 100, count: 600 }]);
    assert_eq!(ids.available(), 602);
    assert_eq!(ids.take(), Some(ItemInstanceId::new(10)));
    assert_eq!(ids.take(), Some(ItemInstanceId::new(11)));
    assert_eq!(ids.take(), Some(ItemInstanceId::new(100)));
    assert!(!ids.wants_block());
    for _ in 0..88 {
        ids.take();
    }
    assert_eq!(ids.available(), 511);
    assert!(ids.wants_block());
    ids.requested();
    assert!(!ids.wants_block());
}

/// Council P7B U10: a converted partner item's numbers are its original's: the sheet reads the original definition
/// (`Gear::worn`), worn by the player or by a partner (`MateGear`).
#[test]
fn a_converted_items_sheet_reads_its_original() {
    use rules::stats::Gear;
    let mut partner_weapon = item(1, ItemVnum::new(1080), 1);
    partner_weapon.lines = Some(Box::new(Lines {
        original: Some(BOW),
        ..Lines::default()
    }));
    assert_eq!(partner_weapon.stats_vnum(), BOW);
    let mut inventory = Inventory::default();
    let mut worn = partner_weapon.clone();
    worn.id = ItemInstanceId::new(2);
    inventory.insert(ItemPlace::Worn(EquipSlot::MainWeapon), worn).unwrap();
    inventory
        .insert(
            ItemPlace::Partner {
                mate: 0,
                part: ids::PartnerPart::Weapon,
            },
            partner_weapon,
        )
        .unwrap();
    assert_eq!(
        Gear::worn(&inventory, EquipSlot::MainWeapon).map(|worn| worn.vnum),
        Some(BOW)
    );
    let gear = world::items::MateGear {
        partner: Some((&inventory, 0)),
        buffs: None,
    };
    assert_eq!(
        Gear::worn(&gear, ids::PartnerPart::Weapon.slot()).map(|worn| worn.vnum),
        Some(BOW)
    );
}

/// An item crosses the realm as text whole (`world::items::item_text`, a mail parcel's item): every value and line
/// reads back, and a line that does not read is refused.
#[test]
fn an_item_reads_back_from_its_text() {
    use content::{Element, ShellGrade};
    use ids::{CellonOptionId, CharacterId, RuneId, ShellOptionId};
    use world::items::{
        CellonLine, Lines, PartnerProgress, PartnerSkill, Perfection, RarityBonus, RuneLine, RuneLines, ShellLine,
        ShellLines, SpecialistProgress, WallTime, item_of_text, item_text,
    };
    let plain = ItemInstance::new(ItemInstanceId::new(7), ItemVnum::new(900), 5);
    assert_eq!(item_of_text(&item_text(&plain)).as_ref(), Some(&plain));
    let mut shell = ShellLines::new(
        80,
        Box::new([ShellLine {
            grade: ShellGrade::Pvp,
            option: ShellOptionId::new(3),
            value: -9,
            weight: 2,
        }]),
    );
    shell.last = Some(1);
    shell.solvent_used = true;
    let mut runes = RuneLines::new(
        4,
        Box::new([RuneLine {
            rune: RuneId::new(2),
            tier: 3,
        }]),
    );
    runes.ruined = true;
    let full = ItemInstance {
        id: ItemInstanceId::new(u64::from(u32::MAX) + 9),
        vnum: ItemVnum::new(1),
        amount: 1,
        rarity: Rarity::new(-2).unwrap(),
        upgrade: 13,
        bonus: RarityBonus {
            min_damage: 1,
            max_damage: -2,
            hit_rate: 3,
            melee_defence: 4,
            ranged_defence: 5,
            magic_defence: 6,
            dodge: 7,
        },
        bound: Some(CharacterId::new(3)),
        lines: Some(Box::new(Lines {
            shell: Some(shell),
            runes: Some(runes),
            cellons: Box::new([CellonLine {
                option: CellonOptionId::new(1),
                value: 50,
            }]),
            fairy_rate: Some(12),
            specialist: Some(SpecialistProgress {
                level: 99,
                xp: 123_456,
                points: [1, 2, 3, 4],
                wings: 5,
                destroyed: true,
                perfection: Perfection {
                    count: 2,
                    values: [1, 2, 3, 4, 5, 6, 7, 8],
                },
                gem_element: Some(Element::Shadow),
                wings_look: 9,
            }),
            partner: Some(PartnerProgress {
                agility: 100,
                skills: [
                    None,
                    Some(PartnerSkill {
                        skill: SkillVnum::new(44),
                        rank: 2,
                    }),
                    None,
                ],
            }),
            fixed: true,
            charges: Some(3),
            resistances: [1, -2, 3, -4],
            original: Some(ItemVnum::new(77)),
        })),
        expires_at: Some(WallTime(-5)),
    };
    assert_eq!(
        item_of_text(&item_text(&full)).as_ref(),
        Some(&full),
        "{}",
        item_text(&full)
    );
    for bad in [
        "",
        "id=0 vnum=1 amount=1",
        "id=1 vnum=1 amount=0",
        "id=1 vnum=1 amount=1 rarity=9",
    ] {
        assert_eq!(item_of_text(bad), None, "{bad}");
    }
    // Pre-unification Batch B parcel item text (format 14 recordings without `lines=`) still decodes cleanly.
    let legacy_plain = "id=7 vnum=900 amount=5 rarity=0 upgrade=0 bonus=0,0,0,0,0,0,0 bound=- expires=-";
    assert_eq!(item_of_text(legacy_plain), Some(plain));
    let legacy_full = concat!(
        "id=4294967304 vnum=1 amount=1 rarity=-2 upgrade=13 bonus=1,-2,3,4,5,6,7 bound=3 expires=-5 ",
        "shell=80:1:1,pvp:3:-9:2 runes=4:1:0,2:3 cellons=1:50 fairy=12 ",
        "sp=99:123456:1,2,3,4:5:1:2:1,2,3,4,5,6,7,8:4:9 ",
        "partner=100,-,44:2,- fixed=1 charges=3 res=1,-2,3,-4 orig=77"
    );
    assert_eq!(item_of_text(legacy_full).as_ref(), Some(&full));
}
