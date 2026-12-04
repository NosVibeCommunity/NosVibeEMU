//! The engine sequences a reload's reconcilers use (`docs/spec/world/runtime.md` §6): the map change to a player's own
//! map (`Request::RejoinMap`) and drawing a map's entities again (`Request::RefreshEntities`). A reload is stood in for
//! by a snapshot restored on other content: the players stand where they stood, on what the new content says.

use crate::support::{
    CHANNEL, ENTITIES_BREAK, FIELD, Harness, SAFE, TOWN, TOWN_GRID, TWIN, cell, content, content_variant, lines,
    registry, registry_with_entities,
};
use content::Content;
use game_api::Registry;
use shard::{FaultReport, Outbound, SaveSnapshot, Shard};
use std::sync::Arc;
use world::Lifecycle;

/// The shard as it is, on `content` with `registry`: what a commit of that content would leave before reconciling.
fn reload(h: &mut Harness, content: Arc<Content>, registry: Arc<Registry>) {
    let snapshot = h.shard.snapshot().unwrap();
    let config = h.shard.config().clone();
    h.shard = Shard::restore(config, content, registry, &snapshot).unwrap();
}

/// The saves sent, as (character, map, cell).
fn saves(outbound: &[Outbound]) -> Vec<(u64, u16, (u16, u16))> {
    outbound
        .iter()
        .filter_map(|message| match message {
            Outbound::Save {
                character,
                snapshot: SaveSnapshot { map, cell },
                ..
            } => Some((character.get(), map.get(), (cell.x, cell.y))),
            _ => None,
        })
        .collect()
}

#[test]
fn a_rejoin_keeps_a_walkable_cell_and_runs_the_whole_map_change_on_the_same_instance() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TOWN, cell(3, 2));
    h.take(1);
    h.take(2);
    h.take_outbound();
    let town = h.shard.world().base_instance(CHANNEL, TOWN).unwrap();
    h.advance_to(5000);
    let entered = map_changed_at(&h, 2);

    h.send(2, &["rejoin"]);
    // Off the map and on it again: the others see it leave and come back, it gets the map join again.
    assert_eq!(h.take(1), lines(&["out 2", "in 2"]));
    assert_eq!(h.take(2), lines(&["c_info 2", "at 1 3 2", "in 1"]));
    assert_eq!(h.location(2), Some((TOWN, cell(3, 2))));
    let player = h.shard.world().player_by_character(ids::CharacterId::new(2)).unwrap();
    assert_eq!(h.shard.world().player(player).unwrap().instance(), Some(town));
    // A map change saves.
    assert_eq!(saves(&h.take_outbound()), [(2, TOWN.get(), (3, 2))]);
    // A reload is not the player's action: its portal cooldown runs on from its own last map change.
    assert_eq!(map_changed_at(&h, 2), entered);
}

/// When character `n` last changed maps.
fn map_changed_at(h: &Harness, n: u64) -> world::GameTime {
    let world = h.shard.world();
    let player = world.player_by_character(ids::CharacterId::new(n)).unwrap();
    world.player(player).unwrap().map_changed_at()
}

#[test]
fn a_rejoin_of_the_last_player_leaves_no_wind_down_behind() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    let town = h.shard.world().base_instance(CHANNEL, TOWN).unwrap();
    let timers = h.shard.pending_timers();
    h.send(1, &["rejoin"]);
    assert_eq!(h.shard.world().instance(town).unwrap().lifecycle(), Lifecycle::Active);
    assert_eq!(
        h.shard.pending_timers(),
        timers,
        "the wind-down scheduled by the leave was cancelled by the join"
    );
    assert_eq!(h.shard.stats().stale_requests, 0);
}

#[test]
fn a_rejoin_on_a_cell_a_reload_blocked_lands_on_the_nearest_walkable_cell() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TOWN, cell(5, 3));
    h.take(1);
    h.take(2);
    // (0, 0) and its ring are blocked now; of ring 2, (2, 0) and (0, 2) are the closest: the lower row wins.
    reload(
        &mut h,
        content_variant(SAFE, "##....\n###...\n......\n......", true),
        registry(),
    );
    assert_eq!(h.location(1), Some((TOWN, cell(0, 0))), "a restore moves nobody");

    h.send(1, &["rejoin"]);
    assert_eq!(h.location(1), Some((TOWN, cell(2, 0))));
    assert_eq!(h.take(1), lines(&["c_info 1", "at 1 2 0", "in 2"]));
    assert_eq!(h.take(2), lines(&["out 1", "in 1"]));
}

#[test]
fn a_rejoin_on_a_map_a_reload_removed_goes_to_the_safe_place() {
    let mut h = Harness::standard();
    h.enter(1, FIELD, cell(4, 1));
    h.enter(2, FIELD, cell(5, 1));
    h.take(1);
    h.take(2);
    h.take_outbound();
    reload(&mut h, content_variant(SAFE, TOWN_GRID, false), registry());
    h.advance_to(5000);
    let entered = map_changed_at(&h, 1);

    h.send(1, &["rejoin"]);
    assert_eq!(h.location(1), Some((SAFE, cell(1, 1))));
    assert_eq!(
        map_changed_at(&h, 1),
        entered,
        "no new portal cooldown at the safe place either"
    );
    let player = h.shard.world().player_by_character(ids::CharacterId::new(1)).unwrap();
    assert_eq!(
        h.shard.world().player(player).unwrap().instance(),
        h.shard.world().base_instance(CHANNEL, SAFE),
        "the safe map's own instance, as any map change"
    );
    assert_eq!(h.take(1), lines(&["c_info 1", "at 3 1 1"]));
    assert_eq!(h.take(2), lines(&["out 1"]));
    assert_eq!(saves(&h.take_outbound()), [(1, SAFE.get(), (1, 1))]);
    // The other player still stands on the removed map until its own rejoin.
    assert_eq!(h.location(2), Some((FIELD, cell(5, 1))));
}

#[test]
fn a_rejoin_on_a_staging_instance_stays_on_it() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.send(1, &["boom"]);
    let staging = {
        let world = h.shard.world();
        let player = world.player_by_character(ids::CharacterId::new(1)).unwrap();
        world.player(player).unwrap().instance().unwrap()
    };
    assert_ne!(Some(staging), h.shard.world().base_instance(CHANNEL, SAFE));
    h.take(1);

    h.send(1, &["rejoin"]);
    let world = h.shard.world();
    let player = world.player_by_character(ids::CharacterId::new(1)).unwrap();
    assert_eq!(world.player(player).unwrap().instance(), Some(staging));
    assert_eq!(h.location(1), Some((SAFE, cell(1, 1))));
    assert_eq!(h.take(1), lines(&["c_info 1", "at 3 1 1"]));
}

#[test]
fn a_refresh_clears_the_instance_and_sends_each_player_its_entity_slots_again() {
    let mut h = Harness::new(content(), registry_with_entities(), 7);
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TOWN, cell(1, 0));
    h.enter(3, FIELD, cell(0, 0));
    // On the town's linked twin: it hears the town, but its map is not the one cleared.
    h.enter(4, TWIN, cell(0, 0));
    assert_eq!(
        h.take(1),
        lines(&["gold 0", "c_info 1", "at 1 0 0", "obj", "gp 1", "npc 1", "in 2", "in 4"]),
        "the map join, entity slots in slot order"
    );
    for n in 2..=4 {
        h.take(n);
    }
    h.take_outbound();

    h.send(2, &["refresh"]);
    // `mapclear`, then the entity slots only (not the map object, not the player's own slots), nobody moves.
    assert_eq!(h.take(1), lines(&["mapclear", "gp 1", "npc 1"]));
    assert_eq!(h.take(2), lines(&["mapclear", "gp 1", "npc 1"]));
    assert!(h.take(3).is_empty());
    assert!(h.take(4).is_empty());
    assert_eq!(h.location(1), Some((TOWN, cell(0, 0))));
    assert!(saves(&h.take_outbound()).is_empty(), "nothing saved changed");
}

#[test]
fn a_fault_in_an_entity_slot_ends_the_refresh_and_moves_the_players_to_safety() {
    let mut h = Harness::new(content(), registry_with_entities(), 7);
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TOWN, cell(1, 0));
    h.send(1, &["mark"]);
    h.take(1);
    h.take(2);
    h.take_outbound();

    ENTITIES_BREAK.with(|broken| broken.set(true));
    h.send(1, &["refresh"]);
    ENTITIES_BREAK.with(|broken| broken.set(false));
    let faults: Vec<FaultReport> = h
        .take_outbound()
        .into_iter()
        .filter_map(|message| match message {
            Outbound::Fault(report) => Some(report),
            _ => None,
        })
        .collect();
    assert_eq!(
        faults,
        [FaultReport {
            system: "drawn",
            during: "entity refresh",
            message: "the NPCs broke".to_owned(),
            instance: Some((TOWN, CHANNEL)),
            players: 2,
        }]
    );
    // Player 1's portal was drawn before the fault; player 2's slots never ran: both joined the safe map whole.
    assert_eq!(
        h.take(1),
        lines(&[
            "mapclear", "gp 1", "c_info 1", "at 3 1 1", "obj", "gp 3", "npc 3", "in 2"
        ])
    );
    assert_eq!(
        h.take(2),
        lines(&["mapclear", "c_info 2", "at 3 1 1", "obj", "gp 3", "npc 3", "in 1"])
    );
    assert_eq!(h.location(2), Some((SAFE, cell(1, 1))));

    // The dropped instance is gone: a later refresh of it is stale and sends nothing.
    let stale = h.shard.stats().stale_requests;
    h.send(1, &["refresh-marked"]);
    assert!(h.take(1).is_empty());
    assert_eq!(h.shard.stats().stale_requests, stale + 1);
}

/// Council P3A: a reload that blocks a whole large map under a full step of players moves them all to safety in that
/// step at little cost: the grid knows it has no walkable cell, so no player's landing scans it, nor its rejoin.
#[test]
fn a_large_map_blocked_whole_under_many_players_is_left_in_one_cheap_step() {
    let grid = |c: char| vec![c.to_string().repeat(1024); 512].join("\n");
    let mut h = Harness::new(content_variant(SAFE, &grid('.'), true), registry(), 7);
    let players = u16::try_from(shard::RECONCILE_BUDGET).unwrap();
    // Entered in one step (the harness decodes every session's output after each of its steps).
    for n in 0..players {
        let enter = shard::Inbound::Enter {
            session: world::SessionId::new(u64::from(n) + 1),
            account: ids::AccountId::new(u64::from(n) + 1),
            role: world::Role::Player,
            character: crate::support::record(u64::from(n) + 1, TOWN, cell(n, 0)),
            save_floor: 0,
            channel: CHANNEL,
            region: proto::Region::English,
        };
        h.shard.handle(enter, h.now, &mut h.queues);
    }
    let blocked = content_variant(SAFE, &grid('#'), true);
    let commit = h.prepare(&blocked);
    let started = std::time::Instant::now();
    h.handle(shard::Inbound::Commit(commit));
    let took = started.elapsed();
    assert_eq!(h.shard.reconciles_pending(), 0, "one step");
    for n in 0..players {
        assert_eq!(
            h.location(u64::from(n) + 1).map(|(map, _)| map),
            Some(SAFE),
            "player {}",
            n + 1
        );
    }
    assert!(took < std::time::Duration::from_secs(10), "the step took {took:?}");
}
