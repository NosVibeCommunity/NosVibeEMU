//! Saves: on map change, periodic, on exit; versions; base maps only; a failed save is retried.

use crate::support::{Harness, TOWN, cell};
use ids::CharacterId;
use shard::{Inbound, Outbound, SaveFailed, SaveSnapshot, Saved};
use world::SessionId;

fn saves(outbound: &[Outbound]) -> Vec<(u64, u16, (u16, u16), u64)> {
    outbound
        .iter()
        .filter_map(|message| match message {
            Outbound::Save {
                character,
                snapshot: SaveSnapshot { map, cell, .. },
                version,
                ..
            } => Some((character.get(), map.get(), (cell.x, cell.y), *version)),
            _ => None,
        })
        .collect()
}

#[test]
fn a_map_change_saves_the_new_place_with_the_next_version() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0)); // Stored at version 3.
    h.take_outbound();
    h.send(1, &["go 2 4 1"]);
    assert_eq!(saves(&h.take_outbound()), [(1, 2, (4, 1), 4)]);
    h.send(1, &["go 1 0 0"]);
    assert_eq!(saves(&h.take_outbound()), [(1, 1, (0, 0), 5)]);
}

#[test]
fn nothing_is_saved_on_a_map_that_is_not_a_base_map() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.send(1, &["go 6 0 0", "walk 1 1"]);
    h.exit(1);
    let outbound = h.take_outbound();
    assert!(saves(&outbound).is_empty(), "{outbound:?}");
    assert!(outbound.contains(&Outbound::Left {
        session: SessionId::new(1),
        character: CharacterId::new(1),
        final_save: None
    }));
}

#[test]
fn leaving_saves_a_moved_player_and_names_the_final_version() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.send(1, &["walk 3 3"]);
    h.exit(1);
    let outbound = h.take_outbound();
    assert_eq!(saves(&outbound), [(1, 1, (3, 3), 4)]);
    assert_eq!(
        outbound.last(),
        Some(&Outbound::Left {
            session: SessionId::new(1),
            character: CharacterId::new(1),
            final_save: Some(4)
        })
    );
}

#[test]
fn periodic_saves_come_within_the_first_interval_then_every_interval_and_only_when_dirty() {
    let interval = 300_000;
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.send(1, &["walk 1 1"]);
    h.take_outbound();
    h.advance_to(interval);
    let first = saves(&h.take_outbound());
    assert_eq!(first, [(1, 1, (1, 1), 4)], "within the first interval");
    // Not dirty: the next periodic save sends nothing.
    h.advance_to(2 * interval);
    assert!(saves(&h.take_outbound()).is_empty());
    h.send(1, &["walk 2 2"]);
    h.advance_to(3 * interval);
    assert_eq!(saves(&h.take_outbound()), [(1, 1, (2, 2), 5)]);
}

#[test]
fn a_failed_save_is_sent_again_at_the_next_periodic_save() {
    let interval = 300_000;
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.send(1, &["go 2 1 1"]);
    assert_eq!(saves(&h.take_outbound()), [(1, 2, (1, 1), 4)]);
    h.handle(Inbound::SaveDone {
        character: CharacterId::new(1),
        session: SessionId::new(1),
        version: 4,
        result: Err(SaveFailed),
    });
    h.advance_to(2 * interval);
    assert_eq!(saves(&h.take_outbound()), [(1, 2, (1, 1), 5)]);
    h.handle(Inbound::SaveDone {
        character: CharacterId::new(1),
        session: SessionId::new(1),
        version: 5,
        result: Ok(Saved::Stored(5)),
    });
    let player = h.shard.world().players().next().unwrap().1;
    assert_eq!((player.save().confirmed, player.save().dirty), (5, false));
}

#[test]
fn a_channel_move_saves_first_and_names_the_save_to_wait_for() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.send(1, &["walk 1 1"]);
    h.take_outbound();
    h.send(1, &["hop 2"]);
    assert_eq!(
        h.take_outbound(),
        [
            Outbound::Save {
                character: CharacterId::new(1),
                session: SessionId::new(1),
                snapshot: SaveSnapshot {
                    map: TOWN,
                    cell: cell(1, 1),
                    hp: 500,
                    mp: 300,
                    levels: world::Levels {
                        level: 10,
                        job: 5,
                        hero: 0
                    },
                    items: world::items::ItemsSnapshot::default(),
                    progress: Default::default(),
                    class: ids::Class::Archer,
                    gender: ids::Gender::Female,
                    hair_style: ids::HairStyle::new(1),
                    hair_color: ids::HairColor::new(2),
                },
                version: 4
            },
            Outbound::ChannelMove {
                session: SessionId::new(1),
                channel: ids::ChannelId::new(2),
                after_save: Some(4)
            },
        ]
    );
    // Nothing changed since and the save is answered: the next move has no save to wait for.
    h.handle(Inbound::SaveDone {
        character: CharacterId::new(1),
        session: SessionId::new(1),
        version: 4,
        result: Ok(Saved::Stored(4)),
    });
    h.send(1, &["hop 3"]);
    assert_eq!(
        h.take_outbound(),
        [Outbound::ChannelMove {
            session: SessionId::new(1),
            channel: ids::ChannelId::new(3),
            after_save: None
        }]
    );
}

#[test]
fn leaving_while_an_earlier_save_is_unanswered_waits_for_that_save() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.send(1, &["go 2 1 1"]);
    assert_eq!(saves(&h.take_outbound()), [(1, 2, (1, 1), 4)]);
    // Nothing changed since the map change's save, which is still being written: the exit waits for it.
    h.exit(1);
    assert_eq!(
        h.take_outbound(),
        [Outbound::Left {
            session: SessionId::new(1),
            character: CharacterId::new(1),
            final_save: Some(4)
        }]
    );
}

#[test]
fn an_answered_save_leaves_nothing_to_wait_for_and_a_failed_one_is_sent_again() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TOWN, cell(1, 0));
    h.send(1, &["go 2 1 1"]);
    h.send(2, &["go 2 2 1"]);
    h.handle(Inbound::SaveDone {
        character: CharacterId::new(1),
        session: SessionId::new(1),
        version: 4,
        result: Ok(Saved::Stored(4)),
    });
    h.handle(Inbound::SaveDone {
        character: CharacterId::new(2),
        session: SessionId::new(2),
        version: 4,
        result: Err(SaveFailed),
    });
    h.take_outbound();
    h.exit(1);
    assert_eq!(
        h.take_outbound(),
        [Outbound::Left {
            session: SessionId::new(1),
            character: CharacterId::new(1),
            final_save: None
        }],
        "durable: nothing to wait for"
    );
    // The failure does not stall the exit: it makes the player dirty, so the exit saves again.
    h.exit(2);
    let outbound = h.take_outbound();
    assert_eq!(saves(&outbound), [(2, 2, (2, 1), 5)]);
    assert!(outbound.contains(&Outbound::Left {
        session: SessionId::new(2),
        character: CharacterId::new(2),
        final_save: Some(5)
    }));
}

#[test]
fn a_channel_move_waits_for_an_unanswered_save_too() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.send(1, &["go 2 1 1"]);
    h.take_outbound();
    h.send(1, &["hop 2"]);
    assert_eq!(
        h.take_outbound(),
        [Outbound::ChannelMove {
            session: SessionId::new(1),
            channel: ids::ChannelId::new(2),
            after_save: Some(4)
        }]
    );
}

#[test]
fn a_save_stored_under_a_higher_version_moves_the_numbering_past_it() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.send(1, &["go 2 1 1"]);
    h.take_outbound();
    // The worker found an older session's save stored at 6 and wrote version 4's state as 7.
    h.handle(Inbound::SaveDone {
        character: CharacterId::new(1),
        session: SessionId::new(1),
        version: 4,
        result: Ok(Saved::Stored(7)),
    });
    h.send(1, &["go 1 0 0"]);
    assert_eq!(saves(&h.take_outbound()), [(1, 1, (0, 0), 8)]);
    h.exit(1);
    assert!(h.take_outbound().contains(&Outbound::Left {
        session: SessionId::new(1),
        character: CharacterId::new(1),
        final_save: Some(8)
    }));
}

/// Y5: off a base map only the position is not saved: an exit there with a changed inventory saves the items, at the
/// place of the last save (here the stored one), and the periodic save does too.
#[test]
fn a_changed_inventory_is_saved_off_a_base_map_at_the_last_saved_place() {
    let interval = 300_000;
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.handle(Inbound::ItemIds {
        runs: vec![world::items::IdRun { first: 1, count: 1024 }].into_boxed_slice(),
    });
    h.send(1, &["go 6 0 0", "walk 1 1"]);
    assert!(saves(&h.take_outbound()).is_empty(), "nothing changed but the position");
    h.send(1, &["make 2024"]);
    h.advance_to(interval);
    let periodic = h.take_outbound();
    assert_eq!(saves(&periodic), [(1, 1, (0, 0), 4)], "the stored place");
    assert_eq!(items_of(&periodic), [vec![1]]);
    h.send(1, &["make 2081"]);
    h.exit(1);
    let outbound = h.take_outbound();
    assert_eq!(saves(&outbound), [(1, 1, (0, 0), 5)]);
    assert_eq!(items_of(&outbound), [vec![1, 2]]);
    assert!(outbound.contains(&Outbound::Left {
        session: SessionId::new(1),
        character: CharacterId::new(1),
        final_save: Some(5)
    }));
}

/// Y5: a failed save off a base map is retried there: the failure marks the items changed again.
#[test]
fn a_failed_save_off_a_base_map_is_retried_there() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.handle(Inbound::ItemIds {
        runs: vec![world::items::IdRun { first: 1, count: 1024 }].into_boxed_slice(),
    });
    h.send(1, &["walk 2 2", "go 2 4 1"]);
    h.send(1, &["go 6 0 0", "make 2024", "burst 1"]);
    let first = saves(&h.take_outbound());
    assert_eq!(
        first.last(),
        Some(&(1, 2, (4, 1), 5)),
        "the last saved place: {first:?}"
    );
    h.handle(Inbound::SaveDone {
        character: CharacterId::new(1),
        session: SessionId::new(1),
        version: 5,
        result: Err(SaveFailed),
    });
    h.exit(1);
    assert_eq!(saves(&h.take_outbound()), [(1, 2, (4, 1), 6)]);
}

fn items_of(outbound: &[Outbound]) -> Vec<Vec<u64>> {
    outbound
        .iter()
        .filter_map(|message| match message {
            Outbound::Save { snapshot, .. } => {
                Some(snapshot.items.items.iter().map(|(_, item)| item.id.get()).collect())
            }
            _ => None,
        })
        .collect()
}
