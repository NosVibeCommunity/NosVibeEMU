//! System timers and ticks on virtual time.

use crate::support::{Harness, TOWN, cell, content, lines};
use game_api::RegistryBuilder;
use std::sync::Arc;
use world::GameTime;

#[test]
fn a_system_timer_fires_at_its_deadline_and_not_before() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.take(1);
    h.advance_to(1_000);
    h.send(1, &["later 250", "later 100"]);
    assert_eq!(h.shard.next_deadline(), Some(GameTime::from_millis(1_100)));
    h.advance_to(1_099);
    assert!(h.take(1).is_empty());
    h.advance_to(1_250);
    assert_eq!(h.take(1), lines(&["ding 100", "ding 250"]));
}

#[test]
fn a_timer_whose_player_left_finds_no_player() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.send(1, &["later 50"]);
    h.exit(1);
    h.advance_to(60);
    assert!(h.take(1).iter().all(|line| !line.starts_with("ding")));
}

#[test]
fn ticks_run_on_active_maps_only_and_skip_what_a_late_shard_missed() {
    let mut builder = RegistryBuilder::new();
    builder.add("probe", crate::support::probe);
    builder.add("ticker", |r| {
        r.tick(|ctx, instance| {
            let now = ctx.now().as_millis();
            ctx.broadcast_text(world::Audience::Map(instance), &format!("tick {now}"));
        });
    });
    let mut h = Harness::new(content(), Arc::new(builder.build().unwrap()), 7);
    assert_eq!(h.shard.next_deadline(), Some(GameTime::from_millis(100)));
    h.enter(1, TOWN, cell(0, 0));
    h.take(1);
    h.advance_to(100);
    h.advance_to(200);
    assert_eq!(h.take(1), lines(&["tick 100", "tick 200"]));
    // Late by 450 ms: one tick, then the rhythm restarts from now.
    h.advance_to(650);
    assert_eq!(h.take(1), lines(&["tick 650"]));
    h.advance_to(749);
    assert!(h.take(1).is_empty());
    // A warm map does not tick.
    h.send(1, &["go 2 0 0"]);
    h.take(1);
    h.advance_to(750);
    assert_eq!(
        h.take(1),
        lines(&["tick 750"]),
        "only the field, where the player is now"
    );
}
