//! Entering and leaving the world: the entry sequence, placement, refusals.

use crate::support::{CHANNEL, Harness, SAFE, TOWN, cell, lines, record};
use content::Place;
use game_api::{DisconnectReason, Event, EventKind, RegistryBuilder};
use ids::{AccountId, ChannelId, MapId};
use proto::Region;
use shard::{Inbound, Outbound};
use std::sync::Arc;
use world::{Role, SessionId};

#[test]
fn entry_sends_the_world_entry_then_the_map_join_in_slot_order() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    // `c_info` is registered after `at` but its slot comes first.
    assert_eq!(h.take(1), lines(&["gold 0", "c_info 1", "at 1 0 0"]));
    h.enter(2, TOWN, cell(3, 0));
    assert_eq!(h.take(2), lines(&["gold 0", "c_info 2", "at 1 3 0", "in 1"]));
    assert_eq!(h.take(1), lines(&["in 2"]));
    assert!(
        h.take_outbound().is_empty(),
        "nothing to save: both stand where they were saved"
    );
}

#[test]
fn a_blocked_stored_cell_becomes_a_random_walkable_cell_of_the_same_map() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(2, 1)); // Blocked in the town's grid.
    let (map, at) = h.location(1).unwrap();
    assert_eq!(map, TOWN);
    assert_ne!(at, cell(2, 1));
    assert!(
        h.shard
            .content()
            .view::<game_api::EngineReads>()
            .grid(TOWN)
            .unwrap()
            .is_walkable(at)
    );
    // A cell outside the grid too.
    h.enter(2, TOWN, cell(400, 400));
    assert_eq!(h.location(2).unwrap().0, TOWN);
}

#[test]
fn a_missing_map_sends_the_character_to_the_safe_place() {
    let mut h = Harness::standard();
    h.enter(1, MapId::new(77), cell(1, 1));
    assert_eq!(h.location(1), Some((SAFE, cell(1, 1))));
    // It moved, so the next save writes the new place.
    assert!(h.shard.world().players().next().unwrap().1.save().dirty);
}

#[test]
fn a_placement_system_chooses_and_a_bad_answer_falls_back_to_the_engines_rule() {
    fn registry() -> Arc<game_api::Registry> {
        let mut builder = RegistryBuilder::new();
        builder.add("probe", crate::support::probe);
        // A new level-1 character starts in the safe room; any other answer is a blocked cell, which is refused.
        builder.add("placement", |r| {
            r.placement(|ctx, player, arrival| {
                let level = ctx.player(player).unwrap().levels.level;
                if arrival.never_saved && level == 1 {
                    Place {
                        map: SAFE,
                        cell: content::CellPos::new(2, 2),
                    }
                } else {
                    Place {
                        map: TOWN,
                        cell: content::CellPos::new(2, 1),
                    }
                }
            });
        });
        Arc::new(builder.build().unwrap())
    }
    let mut h = Harness::new(crate::support::content(), registry(), 7);
    let mut new = record(1, TOWN, cell(0, 0));
    new.save_version = 0;
    new.level = 1;
    h.enter_as(1, Role::Player, new);
    assert_eq!(h.location(1), Some((SAFE, cell(2, 2))));
    h.enter(2, TOWN, cell(4, 3));
    assert_eq!(
        h.location(2),
        Some((TOWN, cell(4, 3))),
        "the engine's rule: the stored cell"
    );
}

/// Council E8: a map-join handler moves the entering player off its stored cell. The entry judges the clean flag by
/// where the player stands after the join, not by the placement it proposed, so the logout saves the new cell.
#[test]
fn a_player_moved_by_a_join_handler_stays_dirty() {
    fn registry() -> Arc<game_api::Registry> {
        let mut builder = RegistryBuilder::new();
        builder.add("probe", crate::support::probe);
        builder.add("nudge", |r| {
            r.on(EventKind::JoinedMap, |ctx, event| {
                let Event::JoinedMap { player } = *event else { return };
                let _ = ctx.move_player(player, cell(1, 0));
            });
        });
        Arc::new(builder.build().unwrap())
    }
    let mut h = Harness::new(crate::support::content(), registry(), 7);
    h.enter(1, TOWN, cell(0, 0));
    assert_eq!(h.location(1), Some((TOWN, cell(1, 0))));
    let player = h.shard.world().players().next().unwrap().1;
    assert!(player.save().dirty, "it no longer stands where it is stored");
    h.take_outbound();
    h.exit(1);
    assert!(
        h.take_outbound().iter().any(|m| matches!(
            m,
            Outbound::Save {
                snapshot: shard::SaveSnapshot { cell: at, .. },
                ..
            } if *at == cell(1, 0)
        )),
        "the logout saves the moved cell"
    );
}

#[test]
fn a_character_or_session_already_in_the_world_is_refused() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.take_outbound();
    // The same character on another session.
    h.handle(Inbound::Enter {
        session: SessionId::new(9),
        account: AccountId::new(1),
        role: Role::Player,
        character: record(1, TOWN, cell(0, 0)),
        save_floor: 0,
        channel: CHANNEL,
        region: Region::English,
    });
    assert_eq!(
        h.take_outbound(),
        [Outbound::Refused {
            session: SessionId::new(9),
            reason: DisconnectReason::Duplicate
        }]
    );
    assert_eq!(h.shard.world().player_count(), 1);
}

#[test]
fn a_channel_of_another_shard_is_refused() {
    let mut h = Harness::standard();
    h.handle(Inbound::Enter {
        session: SessionId::new(1),
        account: AccountId::new(1),
        role: Role::Player,
        character: record(1, TOWN, cell(0, 0)),
        save_floor: 0,
        channel: ChannelId::new(2),
        region: Region::English,
    });
    assert_eq!(
        h.take_outbound(),
        [Outbound::Refused {
            session: SessionId::new(1),
            reason: DisconnectReason::WrongShard
        }]
    );
    assert!(h.take(1).is_empty());
}

#[test]
fn leaving_tells_the_map_and_drops_the_player() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TOWN, cell(1, 0));
    h.take(1);
    h.take_outbound();
    h.exit(2);
    assert_eq!(h.take(1), lines(&["out 2"]));
    assert_eq!(
        h.take_outbound(),
        [Outbound::Left {
            session: SessionId::new(2),
            character: ids::CharacterId::new(2),
            final_save: None
        }]
    );
    assert_eq!(h.shard.world().player_count(), 1);
    h.exit(2); // A second exit of the same session does nothing.
    assert!(h.take_outbound().is_empty());
}

#[test]
fn packets_dispatch_by_header_and_unknown_or_refused_ones_are_counted() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TOWN, cell(1, 0));
    h.take(1);
    h.take(2);
    h.send(1, &["walk 3 2", "nonsense 1 2", "walk x", "echo hello there"]);
    assert_eq!(h.take(2), lines(&["mv 1 3 2"]));
    assert_eq!(h.take(1), lines(&["echo hello there"]));
    assert_eq!(h.location(1), Some((TOWN, cell(3, 2))));
    let stats = h.shard.stats();
    assert_eq!((stats.packets, stats.unknown_packets, stats.refused_packets), (3, 1, 1));
    // Packets of a session that is not in the world are dropped.
    h.send(9, &["walk 1 1"]);
    assert_eq!(h.shard.stats().packets, 3);
}

/// `packets.md` §0: a line whose first word starts with `#` is a dialog answer, read as the packet after the `#` with
/// its `^` as separators (reference server: channel session). A `#` without a header right after it is not a packet.
#[test]
fn a_dialog_answer_is_the_packet_after_its_hash() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.take(1);
    h.send(
        1,
        &[
            "#echo^yes^1",
            " #echo^2",
            "#^echo 3",
            "# echo 4",
            "#nonsense^1",
            "echo #5",
        ],
    );
    assert_eq!(h.take(1), lines(&["echo yes^1", "echo 2", "echo #5"]));
    let stats = h.shard.stats();
    assert_eq!((stats.packets, stats.unknown_packets), (3, 3));
}

#[test]
fn a_character_never_saved_stays_dirty_even_where_it_was_created() {
    let mut h = Harness::standard();
    let mut new = record(1, TOWN, cell(0, 0));
    new.save_version = 0;
    h.enter_as(1, Role::Player, new);
    assert_eq!(h.location(1), Some((TOWN, cell(0, 0))), "the creation row's cell");
    let player = h.shard.world().players().next().unwrap().1;
    assert!(player.save().dirty, "nothing is stored by the world yet");
    h.take_outbound();
    h.exit(1);
    assert!(
        h.take_outbound().contains(&Outbound::Save {
            character: ids::CharacterId::new(1),
            session: world::SessionId::new(1),
            snapshot: shard::SaveSnapshot {
                map: TOWN,
                cell: cell(0, 0),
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
            version: 1
        }),
        "its first save"
    );
}

#[test]
fn a_takeover_numbers_saves_above_the_floor_and_keeps_the_player_dirty() {
    let mut h = Harness::standard();
    // Stored at version 3 when the lobby read it; an older session already took version 5.
    h.enter_above(1, Role::Player, record(1, TOWN, cell(0, 0)), 5);
    let player = h.shard.world().players().next().unwrap().1;
    assert_eq!(
        (player.save().version, player.save().dirty),
        (5, true),
        "the stored row may be behind the database"
    );
    h.take_outbound();
    h.exit(1);
    let outbound = h.take_outbound();
    assert!(
        outbound.iter().any(|m| matches!(m, Outbound::Save { version: 6, .. })),
        "{outbound:?}"
    );
}

#[test]
fn a_character_whose_join_fails_but_lands_in_safety_still_enters_the_world() {
    let mut builder = RegistryBuilder::new();
    builder.add("probe", crate::support::probe);
    builder.add("greeter", |r| {
        r.on(game_api::EventKind::EnteredWorld, |ctx, event| {
            if let game_api::Event::EnteredWorld { player } = *event {
                ctx.send_text(player, "welcome");
            }
        });
    });
    let mut h = Harness::new(crate::support::content(), Arc::new(builder.build().unwrap()), 7);
    // The dungeon's join breaks: the character is moved to the safe room on the way in.
    h.enter(1, crate::support::DUNGEON, cell(0, 0));
    assert_eq!(h.location(1), Some((SAFE, cell(1, 1))));
    assert_eq!(h.take(1).last().map(String::as_str), Some("welcome"));
}
