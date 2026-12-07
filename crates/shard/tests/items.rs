//! Items in the shard: item numbers in blocks (D66), items and their events in every save until the newest is stored
//! (`docs/spec/world/saves.md` §4), entry with stored items, recordings with items (D72).

use crate::support::{Harness, SAFE, TOWN, TOWN_GRID, cell, content_with, record};
use ids::{CharacterId, EquipSlot, ItemInstanceId, ItemVnum, Pocket, Rarity, ShellOptionId, SkillVnum};
use shard::record::{Recording, replay};
use shard::{Inbound, Outbound, SaveFailed, Saved};
use world::items::{
    IdRun, ItemEvent, ItemEventKind, ItemInstance, ItemPlace, ItemsSnapshot, Lines, PendingEvent, RarityBonus,
    ShellLine, ShellLines, Tattoo, WallTime,
};
use world::{GameTime, Role, SessionId};

fn grant(h: &mut Harness, first: u64, count: u32) {
    h.handle(Inbound::ItemIds {
        runs: vec![IdRun { first, count }].into_boxed_slice(),
    });
}

fn asks(outbound: &[Outbound]) -> usize {
    outbound
        .iter()
        .filter(|message| matches!(message, Outbound::ItemIds { count: 1024 }))
        .count()
}

/// An event's key, if a snapshot carried it.
type Key = Option<(u64, u32)>;

/// The saves sent: (version, item numbers, event keys).
fn saves(outbound: Vec<Outbound>) -> Vec<(u64, Vec<u64>, Vec<Key>)> {
    outbound
        .into_iter()
        .filter_map(|message| match message {
            Outbound::Save { snapshot, version, .. } => Some((
                version,
                snapshot.items.items.iter().map(|(_, item)| item.id.get()).collect(),
                snapshot.items.events.iter().map(|pending| pending.key).collect(),
            )),
            _ => None,
        })
        .collect()
}

fn events(h: &Harness) -> Vec<Key> {
    let world = h.shard.world();
    let player = world.player_by_character(CharacterId::new(1)).unwrap();
    world
        .player(player)
        .unwrap()
        .items()
        .events()
        .iter()
        .map(|e| e.key)
        .collect()
}

#[test]
fn a_shard_asks_for_a_block_below_half_and_once_until_it_is_granted() {
    let mut h = Harness::standard();
    // The host sends the first block at the start: nothing is asked before it.
    h.enter(1, TOWN, cell(0, 0));
    assert_eq!(asks(&h.take_outbound()), 0);
    h.send(1, &["make 2024"]);
    assert!(
        h.shard
            .world()
            .player(h.shard.world().players().next().unwrap().0)
            .unwrap()
            .items()
            .is_empty(),
        "no number, no item"
    );
    grant(&mut h, 100, 513);
    assert_eq!(asks(&h.take_outbound()), 0);
    h.send(1, &["make 2024", "make 2081"]);
    assert_eq!(asks(&h.take_outbound()), 1, "511 left");
    h.send(1, &["make 2082"]);
    assert_eq!(asks(&h.take_outbound()), 0, "asked once");
    grant(&mut h, 5000, 1024);
    h.send(1, &["make 2083"]);
    assert_eq!(asks(&h.take_outbound()), 0);
    assert_eq!(h.shard.world().item_ids().available(), 513 - 4 + 1024);
    let items: Vec<u64> = {
        let world = h.shard.world();
        let player = world.player_by_character(CharacterId::new(1)).unwrap();
        world
            .player(player)
            .unwrap()
            .items()
            .items()
            .map(|(_, item)| item.id.get())
            .collect()
    };
    assert_eq!(items, [100, 101, 102, 103]);
}

#[test]
fn every_save_carries_every_item_and_the_events_until_the_newest_save_is_stored() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    grant(&mut h, 1, 1024);
    h.take_outbound();
    h.send(1, &["make 2024", "burst 1"]);
    assert_eq!(saves(h.take_outbound()), [(4, vec![1], vec![Some((4, 0))])]);
    h.send(1, &["make 2081", "burst 1"]);
    assert_eq!(
        saves(h.take_outbound()),
        [(5, vec![1, 2], vec![Some((4, 0)), Some((5, 0))])]
    );
    // Version 4 stored (or replaced by 5): 5 carries its events again, so they wait for 5.
    h.handle(Inbound::SaveDone {
        character: CharacterId::new(1),
        session: SessionId::new(1),
        version: 4,
        result: Ok(Saved::Stored(4)),
    });
    assert_eq!(events(&h), [Some((4, 0)), Some((5, 0))]);
    // Version 5 failed: the events wait, the next save carries them again.
    h.handle(Inbound::SaveDone {
        character: CharacterId::new(1),
        session: SessionId::new(1),
        version: 5,
        result: Err(SaveFailed),
    });
    h.send(1, &["burst 1"]);
    assert_eq!(
        saves(h.take_outbound()),
        [(6, vec![1, 2], vec![Some((4, 0)), Some((5, 0))])]
    );
    h.handle(Inbound::SaveDone {
        character: CharacterId::new(1),
        session: SessionId::new(1),
        version: 6,
        result: Ok(Saved::Stored(6)),
    });
    assert_eq!(events(&h), []);
    // Nothing changed since: no save.
    h.send(1, &["burst 1"]);
    assert_eq!(saves(h.take_outbound()), []);
}

#[test]
fn a_character_enters_with_its_items_and_saves_events_handed_over_at_once() {
    let mut h = Harness::standard();
    let mut character = record(1, TOWN, cell(0, 0));
    let sword = ItemInstance::new(ItemInstanceId::new(40), ItemVnum::new(1), 1);
    character.items = Box::new(ItemsSnapshot {
        items: vec![(ItemPlace::Worn(EquipSlot::MainWeapon), sword)],
        tattoos: [None; 2],
        events: vec![PendingEvent {
            event: ItemEvent {
                at: GameTime::from_millis(3),
                kind: ItemEventKind::Changed,
                item: Some(ItemInstanceId::new(40)),
                vnum: ItemVnum::new(1),
                amount: 1,
                source: "an older session".into(),
                detail: None,
            },
            key: Some((3, 0)),
        }],
    });
    h.enter_above(1, Role::Player, character, 3);
    h.take_outbound();
    h.send(1, &["burst 1"]);
    assert_eq!(saves(h.take_outbound()), [(4, vec![40], vec![Some((3, 0))])]);
}

#[test]
fn an_entry_whose_items_do_not_restore_is_refused() {
    let mut h = Harness::standard();
    let mut character = record(1, TOWN, cell(0, 0));
    let place = ItemPlace::Pocket(Pocket::Etc, 0);
    character.items.items = vec![
        (place, ItemInstance::new(ItemInstanceId::new(1), ItemVnum::new(2024), 1)),
        (place, ItemInstance::new(ItemInstanceId::new(2), ItemVnum::new(2024), 1)),
    ];
    h.enter_as(1, Role::Player, character);
    assert!(
        h.take_outbound()
            .iter()
            .any(|message| matches!(message, Outbound::Refused { .. })),
        "refused, never entered with fewer items"
    );
    assert_eq!(h.shard.world().player_count(), 0);
}

#[test]
fn a_recording_with_items_reads_back_and_replays() {
    let mut h = Harness::standard();
    let mut character = record(1, TOWN, cell(0, 0));
    let mut shelled = ItemInstance::new(ItemInstanceId::new(40), ItemVnum::new(1), 1);
    shelled.rarity = Rarity::new(-2).unwrap();
    shelled.upgrade = 13;
    shelled.bonus = RarityBonus {
        min_damage: 4,
        dodge: -1,
        ..RarityBonus::NONE
    };
    shelled.bound = Some(CharacterId::new(1));
    shelled.expires_at = Some(WallTime(1_900_000_000_000_000));
    shelled.lines = Some(Box::new(Lines {
        shell: Some(ShellLines {
            level: 90,
            lines: vec![ShellLine {
                grade: content::ShellGrade::Pvp,
                option: ShellOptionId::new(1),
                value: 180,
                weight: 2,
            }]
            .into_boxed_slice(),
            last: Some(0),
            solvent_used: true,
        }),
        runes: Some(world::items::RuneLines {
            ruined: true,
            ..world::items::RuneLines::new(3, Box::default())
        }),
        fairy_rate: Some(3),
        // Lines version 3 (D145): every value, so the recording carries them.
        specialist: Some(world::items::SpecialistProgress {
            destroyed: true,
            perfection: world::items::Perfection {
                count: 9,
                values: [1, 2, 3, 4, 5, 6, 7, 50],
            },
            gem_element: Some(content::Element::Light),
            wings_look: 4,
            ..world::items::SpecialistProgress::NEW
        }),
        fixed: true,
        charges: Some(2),
        resistances: [2, 0, -1, 5],
        original: Some(ids::ItemVnum::new(4)),
        ..Lines::default()
    }));
    character.items.items = vec![(ItemPlace::Worn(EquipSlot::MainWeapon), shelled)];
    character.items.tattoos = [
        None,
        Some(Tattoo {
            skill: SkillVnum::new(700),
            level: 9,
        }),
    ];
    grant(&mut h, 1, 1024);
    h.enter_as(1, Role::Player, character.clone());
    h.send(1, &["make 2024 3"]);
    h.take_outbound();
    h.shard.start_recording().unwrap();
    // A second character enters while recording: its items are in its `enter`.
    let mut second = record(2, TOWN, cell(1, 0));
    second.items = character.items.clone();
    second.items.items[0].1.id = ItemInstanceId::new(41);
    // With a tattoo change not stored yet: an event of no item (PR #12 P2).
    second.items.events = vec![PendingEvent {
        event: ItemEvent {
            at: GameTime::from_millis(3),
            kind: ItemEventKind::Tattoo,
            item: None,
            vnum: ItemVnum::new(900),
            amount: 1,
            source: "command player.tattoo by operator".into(),
            detail: Some(r#"{"slot":1,"before":null,"after":{"skill":700,"level":9}}"#.into()),
        },
        key: None,
    }];
    h.enter_as(2, Role::Player, second);
    h.send(1, &["make 2081 1 with\\ space", "burst 1"]);
    grant(&mut h, 3000, 7);
    h.exit(2);
    let recording = h.shard.stop_recording().unwrap();
    let text = recording.to_text();
    assert!(
        text.contains("item place=worn:main_weapon id=40 vnum=1 amount=1 rarity=-2 upgrade=13"),
        "{text}"
    );
    assert!(text.contains("shell=90,pvp:1:180"), "{text}");
    assert!(text.contains("tattoos=-,700:9"), "{text}");
    assert!(text.contains("item_ids runs=3000+7"), "{text}");
    assert!(text.contains("kind=tattoo item=- vnum=900 amount=1"), "{text}");
    let read = Recording::from_text(&text).unwrap();
    assert_eq!(read, recording);
    assert_eq!(read.to_text(), text);
    replay(&read, crate::support::content(), crate::support::registry()).unwrap();
}

/// The items made for the player: the vnums of its `created` events, in order.
fn made(h: &Harness) -> Vec<u32> {
    let world = h.shard.world();
    let player = world.player_by_character(CharacterId::new(1)).unwrap();
    let p = world.player(player).unwrap();
    p.items()
        .events()
        .iter()
        .filter(|pending| pending.event.kind == ItemEventKind::Created)
        .map(|pending| pending.event.vnum.get())
        .collect()
}

/// PR #12 P3: while the host blocks an item (`Inbound::ItemBlock`, before a removing commit's last count), no new
/// instance of it is made, whatever makes it (every new item takes its number from `World::new_item_id`); the block is
/// lifted by its reload's lift or by the next commit. Q1: a block or lift of an older reload than the latest seen is
/// ignored (a late block sets nothing nobody lifts; a late lift does not lift a later reload's block). A recording
/// carries the block (its snapshot, its messages) and replays it.
#[test]
fn a_blocked_item_is_not_made_until_the_block_is_lifted_or_a_commit_comes() {
    let mut h = Harness::standard();
    grant(&mut h, 1, 1024);
    h.enter_as(1, Role::Player, record(1, TOWN, cell(0, 0)));
    h.take_outbound();
    let block = |generation: u64, vnums: &[u32]| Inbound::ItemBlock {
        generation,
        vnums: vnums.iter().copied().map(ItemVnum::new).collect(),
    };
    let lift = |generation: u64| Inbound::ItemLift { generation };
    h.handle(block(1, &[2024]));
    h.shard.start_recording().unwrap();
    h.send(1, &["make 2024 1", "make 2081 1"]);
    assert_eq!(made(&h), [2081], "2024 is blocked, 2081 is made");
    h.handle(lift(1));
    h.send(1, &["make 2024 1"]);
    assert_eq!(made(&h), [2081, 2024], "lifted");
    // Reload 1's block arriving after its lift is ignored.
    h.handle(block(1, &[2024]));
    h.send(1, &["make 2024 1"]);
    assert_eq!(made(&h), [2081, 2024, 2024], "a late block is ignored");
    // Reload 2 blocks; reload 1's late lift leaves it.
    h.handle(block(2, &[2024]));
    h.handle(lift(1));
    h.send(1, &["make 2024 1"]);
    assert_eq!(made(&h), [2081, 2024, 2024], "an older lift leaves a later block");
    h.commit(&content_with(SAFE, TOWN_GRID, true, |world| {
        world.portals.cooldown_ms = 5000
    }));
    h.send(1, &["make 2024 1"]);
    assert_eq!(made(&h), [2081, 2024, 2024, 2024], "a commit lifts it");
    let recording = h.shard.stop_recording().unwrap();
    let text = recording.to_text();
    assert!(
        text.contains(" item_block=1:2024 day=0 next_joint=0 next_group=0 invitations=-\n"),
        "{text}"
    );
    assert!(text.contains("item_lift generation=1\n"), "{text}");
    assert!(text.contains("item_block generation=2 vnums=2024\n"), "{text}");
    let read = Recording::from_text(&text).unwrap();
    assert_eq!(read, recording);
    replay(&read, crate::support::content(), crate::support::registry()).unwrap();
}
