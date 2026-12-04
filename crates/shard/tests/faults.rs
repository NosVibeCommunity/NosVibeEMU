//! Fault containment: a panic drops its map instance, moves its players to safety, and the shard keeps running.

use crate::support::{
    CHANNEL, DUNGEON, FIELD, Harness, SAFE, TOWN, TWIN, cell, content, content_with_safe, lines, registry,
};
use game_api::DisconnectReason;
use game_api::{MapJoinSlot, RegistryBuilder};
use shard::{FaultReport, Outbound};
use std::sync::Arc;

fn faults(outbound: &[Outbound]) -> Vec<FaultReport> {
    outbound
        .iter()
        .filter_map(|message| match message {
            Outbound::Fault(report) => Some(report.clone()),
            _ => None,
        })
        .collect()
}

#[test]
fn a_panicking_packet_handler_drops_its_map_and_moves_its_players_to_the_safe_place() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TOWN, cell(1, 0));
    h.enter(3, FIELD, cell(0, 0));
    for n in 1..=3 {
        h.take(n);
    }
    h.take_outbound();
    let town = h.shard.world().base_instance(CHANNEL, TOWN).unwrap();

    h.send(1, &["boom"]);
    let outbound = h.take_outbound();
    assert_eq!(
        faults(&outbound),
        [FaultReport {
            system: "probe",
            during: "packet",
            message: "boom".to_owned(),
            instance: Some((TOWN, CHANNEL)),
            players: 2,
        }]
    );
    assert!(h.shard.world().instance(town).is_none());
    // Both town players stand in the safe room and got its map join; the request made before the panic never ran.
    assert_eq!(h.location(1), Some((SAFE, cell(1, 1))));
    assert_eq!(h.location(2), Some((SAFE, cell(1, 1))));
    assert_eq!(h.take(1), lines(&["c_info 1", "at 3 1 1", "in 2"]));
    assert_eq!(h.take(2), lines(&["c_info 2", "at 3 1 1", "in 1"]));
    // The field never noticed.
    assert!(h.take(3).is_empty());
    assert_eq!(h.location(3), Some((FIELD, cell(0, 0))));

    // The shard runs on, and the town comes back fresh for the next visitor.
    h.send(1, &["go 1 0 0"]);
    assert_eq!(h.location(1), Some((TOWN, cell(0, 0))));
    assert_ne!(h.shard.world().base_instance(CHANNEL, TOWN), Some(town));
}

/// Council B R3: the players of the failed instance's linked instance saw its players; they are told each left
/// (`out`) before the instance is dropped, so nobody stays drawn on the twin (`visibility.md` §3).
#[test]
fn a_failed_instance_tells_its_linked_instance_that_its_players_left() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TOWN, cell(1, 0));
    h.enter(3, TWIN, cell(0, 0));
    for n in 1..=3 {
        h.take(n);
    }
    h.take_outbound();

    h.send(1, &["boom"]);
    assert_eq!(faults(&h.take_outbound()).len(), 1);
    assert_eq!(h.location(3), Some((TWIN, cell(0, 0))));
    assert_eq!(h.take(3), lines(&["out 1 1", "out 1 2"]));
}

#[test]
fn a_map_join_that_breaks_moves_the_joiner_to_the_safe_place() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.take(1);
    h.take_outbound();
    h.send(1, &["go 5 0 0"]);
    let outbound = h.take_outbound();
    let reports = faults(&outbound);
    assert_eq!(reports.len(), 1);
    assert_eq!(
        (reports[0].during, reports[0].instance),
        ("map join", Some((DUNGEON, CHANNEL)))
    );
    assert_eq!(h.location(1), Some((SAFE, cell(1, 1))));
    // The broken join sent `c_info` before failing; then the safe room's join.
    assert_eq!(h.take(1), lines(&["c_info 1", "c_info 1", "at 3 1 1"]));
    assert!(
        !outbound.iter().any(|m| matches!(m, Outbound::Save { .. })),
        "the failed map change saves nothing"
    );
}

#[test]
fn a_fault_while_moving_players_to_safety_disconnects_them_and_ends() {
    // The safe place is the broken dungeon: recovery itself fails.
    let mut h = crate::support::Harness::new(content_with_safe(DUNGEON), registry(), 7);
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TOWN, cell(1, 0));
    h.take_outbound();
    h.send(1, &["boom"]);
    let outbound = h.take_outbound();
    assert_eq!(
        faults(&outbound).len(),
        2,
        "the town, then the staging dungeon once: the second evacuee is not sent into a failed instance"
    );
    let disconnected: Vec<_> = outbound
        .iter()
        .filter_map(|m| match m {
            Outbound::Disconnect {
                session,
                reason: DisconnectReason::Fault,
            } => Some(session.get()),
            _ => None,
        })
        .collect();
    assert_eq!(disconnected, [1, 2]);
    assert_eq!((h.location(1), h.location(2)), (None, None));
    // They still leave cleanly when their connections end.
    h.exit(1);
    h.exit(2);
    assert_eq!(h.shard.world().player_count(), 0);
}

#[test]
fn events_and_requests_that_feed_each_other_forever_are_cut_off() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.take_outbound();
    h.send(1, &["spin"]);
    let reports = faults(&h.take_outbound());
    assert_eq!(reports.len(), 1);
    assert_eq!((reports[0].system, reports[0].during), ("engine", "settle"));
    // The shard still answers.
    h.send(1, &["echo still here"]);
    assert_eq!(h.take(1).last().map(String::as_str), Some("echo still here"));
}

#[test]
fn exactly_the_settle_budget_is_not_an_overrun_and_one_more_is() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.take_outbound();
    h.send(1, &["burst 4096"]);
    assert!(
        faults(&h.take_outbound()).is_empty(),
        "4096 settle steps fit the budget"
    );
    h.send(1, &["burst 4097"]);
    let reports = faults(&h.take_outbound());
    assert_eq!(reports.len(), 1);
    assert_eq!((reports[0].system, reports[0].during), ("engine", "settle"));
}

#[test]
fn a_failed_handler_takes_its_output_and_the_timers_it_scheduled_with_it() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.take(1);
    h.send(1, &["doomed"]);
    assert_eq!(h.take(1), lines(&["c_info 1", "at 3 1 1"]), "only the safe room's join");
    h.advance_to(1_000);
    assert!(h.take(1).is_empty(), "the timer was never scheduled");
}

#[test]
fn a_failed_handler_leaves_the_timers_it_cancelled() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.send(1, &["pin 50", "unpin-boom"]);
    h.take(1);
    h.advance_to(60);
    assert_eq!(h.take(1), lines(&["ding 50"]), "the cancellation died with the handler");
}

#[test]
fn a_failed_timer_is_reported_under_the_system_that_scheduled_it() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.send(1, &["time-bomb"]);
    h.take_outbound();
    h.advance_to(10);
    let reports = faults(&h.take_outbound());
    assert_eq!(reports.len(), 1);
    assert_eq!(
        (reports[0].system, reports[0].during, reports[0].instance),
        ("probe", "timer", Some((TOWN, CHANNEL)))
    );
}

#[test]
fn a_recovery_that_fails_disconnects_the_evacuees_only_not_the_players_already_on_the_safe_map() {
    // A second system whose map join breaks for a sitting player: recovery itself fails for the evacuees.
    let mut builder = RegistryBuilder::new();
    builder.add("probe", crate::support::probe);
    builder.add("fragile", |r| {
        r.packet("sit", |ctx, player, _| {
            if let Some(p) = ctx.player_mut(player) {
                p.flags.sitting = true;
            }
            Ok(())
        });
        r.map_join(MapJoinSlot::Condition, |ctx, player| {
            assert!(!ctx.player(player).is_some_and(|p| p.flags.sitting), "a sitting join");
        });
    });
    let mut h = Harness::new(content(), Arc::new(builder.build().unwrap()), 7);
    h.enter(3, SAFE, cell(2, 2));
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TOWN, cell(1, 0));
    h.send(1, &["sit"]);
    h.send(2, &["sit"]);
    let safe_room = h.shard.world().base_instance(CHANNEL, SAFE);
    h.take(3);
    h.take_outbound();

    h.send(1, &["boom"]);
    let outbound = h.take_outbound();
    let reports = faults(&outbound);
    assert_eq!(reports.len(), 2, "{reports:?}");
    assert_eq!((reports[1].instance, reports[1].players), (Some((SAFE, CHANNEL)), 1));
    let disconnected: Vec<u64> = outbound
        .iter()
        .filter_map(|m| match m {
            Outbound::Disconnect { session, .. } => Some(session.get()),
            _ => None,
        })
        .collect();
    assert_eq!(disconnected, [1, 2], "the evacuees only");
    // The player who already stood on the safe map saw nothing of it.
    assert_eq!(h.location(3), Some((SAFE, cell(2, 2))));
    assert_eq!(h.shard.world().base_instance(CHANNEL, SAFE), safe_room);
    assert!(h.take(3).is_empty());
}

#[test]
fn evacuees_are_staged_on_a_fresh_instance_of_the_safe_map() {
    let mut h = Harness::standard();
    h.enter(3, SAFE, cell(2, 2));
    h.enter(1, TOWN, cell(0, 0));
    h.take(3);
    h.take(1);
    h.send(1, &["boom"]);
    assert_eq!(h.location(1), Some((SAFE, cell(1, 1))));
    let world = h.shard.world();
    let staged = world
        .player(world.player_by_session(world::SessionId::new(1)).unwrap())
        .unwrap()
        .instance();
    assert_ne!(
        staged,
        world.base_instance(CHANNEL, SAFE),
        "not the safe map's own instance"
    );
    assert!(h.take(3).is_empty(), "nobody arrived on the ordinary safe room");
}
