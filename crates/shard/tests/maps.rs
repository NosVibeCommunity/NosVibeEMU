//! Map changes and the map lifecycle.

use crate::support::{CAVE, FIELD, Harness, TOWN, cell, lines};
use world::Lifecycle;

#[test]
fn a_map_change_tells_the_old_map_then_joins_the_new_one() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TOWN, cell(1, 0));
    h.enter(3, FIELD, cell(0, 0));
    for n in 1..=3 {
        h.take(n);
    }
    h.send(2, &["go 2 5 1"]);
    assert_eq!(h.take(1), lines(&["out 2"]));
    assert_eq!(h.take(2), lines(&["c_info 2", "at 2 5 1", "in 3"]));
    assert_eq!(h.take(3), lines(&["in 2"]));
    assert_eq!(h.location(2), Some((FIELD, cell(5, 1))));
}

#[test]
fn a_map_change_to_a_missing_map_or_a_blocked_cell_is_ignored() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.take(1);
    h.send(1, &["go 77", "go 1 2 1", "go 1 99 99"]);
    assert!(h.take(1).is_empty());
    assert_eq!(h.location(1), Some((TOWN, cell(0, 0))));
    assert_eq!(h.shard.stats().stale_requests, 3);
}

#[test]
fn a_map_change_without_a_cell_lands_on_a_walkable_cell() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.send(1, &["go 6"]);
    let (map, at) = h.location(1).unwrap();
    assert_eq!(map, CAVE);
    assert!(
        h.shard
            .content()
            .view::<game_api::EngineReads>()
            .grid(CAVE)
            .unwrap()
            .is_walkable(at)
    );
}

#[test]
fn an_empty_map_winds_down_after_the_idle_time_unless_someone_comes_back() {
    let mut h = Harness::standard();
    let idle_ms = 300_000;
    h.enter(1, TOWN, cell(0, 0));
    let town = h.shard.world().base_instance(crate::support::CHANNEL, TOWN).unwrap();
    h.advance_to(1_000);
    h.send(1, &["go 2 0 0"]);
    assert!(matches!(
        h.shard.world().instance(town).unwrap().lifecycle(),
        Lifecycle::Warm { .. }
    ));

    // Back before the deadline: the wind-down is cancelled.
    h.advance_to(100_000);
    h.send(1, &["go 1 0 0"]);
    assert_eq!(h.shard.world().instance(town).unwrap().lifecycle(), Lifecycle::Active);
    h.advance_to(1_000 + idle_ms);
    assert!(h.shard.world().instance(town).is_some(), "the first wind-down is stale");

    // Gone again: the town winds down exactly at its deadline.
    h.send(1, &["go 2 0 0"]);
    let left_at = 1_000 + idle_ms;
    h.advance_to(left_at + idle_ms - 1);
    assert!(h.shard.world().instance(town).is_some());
    h.advance_to(left_at + idle_ms);
    assert!(h.shard.world().instance(town).is_none());
    assert_eq!(h.shard.world().instance_count(), 1, "only the field runs");
}

#[test]
fn trips_between_empty_maps_keep_one_wind_down_per_map() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    let before = h.shard.pending_timers();
    for n in 0..50 {
        h.advance_to(1_000 * (n + 1));
        h.send(1, &[if n % 2 == 0 { "go 2 0 0" } else { "go 1 0 0" }]);
    }
    // The map left last waits for its wind-down; the one the player stands on has none.
    assert_eq!(h.shard.pending_timers(), before + 1);
}
