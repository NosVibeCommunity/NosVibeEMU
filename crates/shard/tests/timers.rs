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
    // No instance is active: nothing to tick, nothing wakes the shard (plan §6).
    assert_eq!(h.shard.next_deadline(), None);
    h.enter(1, TOWN, cell(0, 0));
    // The first active instance arms the tick at the next multiple of the tick's period.
    assert_eq!(h.shard.next_deadline(), Some(GameTime::from_millis(100)));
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
    // The last active instance goes warm: the deadline is cleared, and no tick runs however late it is.
    h.exit(1);
    assert_eq!(
        h.shard.next_deadline().filter(|&at| at < GameTime::from_millis(1_000)),
        None
    );
    h.advance_to(5_000);
    assert!(h.take(1).is_empty());
    // A player back arms it again, on the period's grid.
    h.enter(2, TOWN, cell(0, 0));
    h.take(2);
    assert_eq!(h.shard.next_deadline(), Some(GameTime::from_millis(5_100)));
    h.advance_to(5_100);
    assert_eq!(h.take(2), lines(&["tick 5100"]));
}

#[test]
fn a_player_who_left_takes_its_periodic_save_timer_with_it() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.exit(1);
    // Past the first save interval and the town's wind-down: only the wind-down fires.
    h.advance_to(10 * 300_000);
    assert_eq!(h.shard.stats().timers, 1, "the wind-down only");
    assert_eq!(h.shard.next_deadline(), None);
}

#[test]
fn a_stopped_shard_runs_no_timer_or_tick_and_has_no_deadline() {
    let mut builder = RegistryBuilder::new();
    builder.add("probe", crate::support::probe);
    builder.add("ticker", |r| {
        r.tick(|ctx, instance| ctx.broadcast_text(world::Audience::Map(instance), "tick"));
    });
    let mut h = Harness::new(content(), Arc::new(builder.build().unwrap()), 7);
    h.enter(1, TOWN, cell(0, 0));
    h.send(1, &["later 50"]);
    h.handle(shard::Inbound::Shutdown);
    assert!(h.shard.is_stopped());
    assert_eq!(h.shard.next_deadline(), None, "nothing wakes a stopped shard");
    let fired = h.shard.stats().timers;
    h.advance_to(10 * 300_000);
    assert_eq!(
        h.shard.stats().timers,
        fired,
        "the wind-down and the system timer never fire"
    );
    assert!(h.take(1).iter().all(|line| line != "tick" && !line.starts_with("ding")));
}

#[test]
fn a_map_emptied_by_an_earlier_tick_of_the_same_round_is_not_ticked() {
    let mut builder = RegistryBuilder::new();
    builder.add("probe", crate::support::probe);
    builder.add("ticker", |r| {
        r.tick(|ctx, instance| {
            let map = ctx.world().instance(instance).unwrap().map();
            ctx.broadcast_text(world::Audience::Shard, &format!("tick {}", map.get()));
            // The town's tick calls everyone on the field over: the field goes warm in the same round.
            if map == TOWN
                && let Some(field) = ctx
                    .world()
                    .base_instance(crate::support::CHANNEL, crate::support::FIELD)
            {
                let players: Vec<_> = ctx.world().instance(field).unwrap().players().to_vec();
                for player in players {
                    ctx.request(game_api::Request::ChangeMap {
                        player,
                        map: TOWN,
                        cell: Some(cell(5, 3)),
                    });
                }
            }
        });
    });
    let mut h = Harness::new(content(), Arc::new(builder.build().unwrap()), 7);
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, crate::support::FIELD, cell(0, 0));
    h.take(1);
    h.advance_to(100);
    assert_eq!(
        h.take(1)
            .iter()
            .filter(|line| line.starts_with("tick"))
            .collect::<Vec<_>>(),
        ["tick 1"],
        "the field went warm before its turn"
    );
}
