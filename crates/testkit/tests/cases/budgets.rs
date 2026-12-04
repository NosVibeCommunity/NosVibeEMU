//! The budgets measured on every pull request (`docs/spec/toolkit/budgets.md`): allocations on the hot paths, the
//! size estimators in the simulator, maps idling out. Each checks its number against `xtask/budgets.json` and reports
//! it to `xtask mem --sim`. The test binary installs the counting allocator (`tests/main.rs`).

use content::{CellFlags, CellPos, Content};
use ids::{AccountId, ChannelId, CharacterId, MapId};
use std::sync::Arc;
use testkit::budgets::{BENCH_MV, StepBench, bench_character, check, report};
use testkit::harness::synthetic_content;
use testkit::sim::{Login, Region, Role, SimConfig, Simulator};

const TOWN: MapId = MapId::new(1);
const SQUARE: CellPos = CellPos::new(12, 6);

/// Allocations of the calling thread while `run` runs.
fn allocations(run: impl FnOnce()) -> u64 {
    assert!(
        telemetry::installed(),
        "the test binary installs the counting allocator"
    );
    let before = telemetry::thread_counters();
    run();
    telemetry::thread_counters().since(before).allocations
}

/// `run` `rounds` times after `warm` rounds unmeasured; allocations per round.
fn per_round(warm: u32, rounds: u32, mut run: impl FnMut(u32)) -> f64 {
    for n in 0..warm {
        run(n);
    }
    let total = allocations(|| {
        for n in 0..rounds {
            run(warm + n);
        }
    });
    total as f64 / f64::from(rounds)
}

/// An inbound packet no system handles (a `walk` before the movement system, batch B): queue, header, counters.
#[test]
fn an_inbound_packet_allocates_nothing_after_warm_up() {
    let mut bench = StepBench::new(synthetic_content(), 10, TOWN, SQUARE).unwrap();
    let per_packet = per_round(100, 1000, |n| {
        let line = if n % 2 == 0 { "walk 13 6 1 11" } else { "walk 12 6 1 11" };
        bench.send(1, &[line]);
    });
    check("inbound_packet_allocations", per_packet).unwrap();
}

/// A walk-shaped packet handled, the player moved and `mv` broadcast to the nine others of its map: the engine's
/// parse, dispatch, encode-once and per-session append (with the bench system; movement's own `walk` joins with batch B).
#[test]
fn a_move_broadcast_allocates_nothing_after_warm_up() {
    let mut bench = StepBench::new(synthetic_content(), 10, TOWN, SQUARE).unwrap();
    let a = format!("{BENCH_MV} 13 6 1 11");
    let b = format!("{BENCH_MV} 12 6 1 11");
    let per_broadcast = per_round(100, 1000, |n| {
        let session = 1 + u64::from(n % 10);
        bench.send(session, &[if n % 20 < 10 { &a } else { &b }]);
    });
    assert!(bench.shard().stats().packets >= 1100, "{:?}", bench.shard().stats());
    assert_eq!(bench.shard().stats().refused_packets, 0);
    check("mv_broadcast_allocations", per_broadcast).unwrap();
}

/// A player entity and a crowded map instance, estimated by `heap_bytes()` (plan §11: ≤ 1 KB, ≤ 16 KB).
#[test]
fn a_player_and_a_crowded_map_fit_their_budgets() {
    let bench = StepBench::new(synthetic_content(), 100, TOWN, SQUARE).unwrap();
    let world = bench.shard().world();
    assert_eq!(world.player_count(), 100);
    let player = world
        .players()
        .filter_map(|(key, _)| world.player_bytes(key))
        .max()
        .unwrap();
    let (instance, _) = world.instances().next().unwrap();
    let instance = world.instance_bytes(instance).unwrap();
    check("player_entity_bytes", player as f64).unwrap();
    check("map_instance_bytes", instance as f64).unwrap();
}

/// A map nobody visits costs nothing in the world: its grid is the content's, shared.
#[test]
fn cold_maps_cost_nothing() {
    let content = synthetic_content();
    let bench = StepBench::new(Arc::clone(&content), 0, TOWN, SQUARE).unwrap();
    assert!(content.maps().len() > 1);
    let cold = bench.shard().world().heap_bytes();
    check("cold_map_bytes", cold as f64).unwrap();
}

/// The first walkable cell of a map, row by row.
fn walkable_cell(content: &Content, map: MapId) -> CellPos {
    let grid = content.map(map).unwrap().grid();
    let index = grid
        .cells()
        .iter()
        .position(|&cell| CellFlags::new(cell).is_walkable())
        .unwrap();
    let width = usize::from(grid.width());
    CellPos::new(
        u16::try_from(index % width).unwrap(),
        u16::try_from(index / width).unwrap(),
    )
}

/// Players warm every map of five channels (20 instances on the synthetic content), leave, and the virtual clock
/// passes the idle time: the world is back to the bytes of the same cycle before (plan: "maps idle out").
#[test]
fn maps_idle_out_back_to_the_baseline() {
    let content = synthetic_content();
    let channels: Vec<ChannelId> = (1..=5).map(ChannelId::new).collect();
    let config = SimConfig {
        channels: channels.clone(),
        ..SimConfig::default()
    };
    let mut sim = Simulator::with_game(Arc::clone(&content), config).unwrap();
    let maps: Vec<MapId> = content.maps().iter().map(|map| map.id()).collect();
    let mut places = Vec::new();
    for &channel in &channels {
        for &map in &maps {
            places.push((channel, map));
        }
    }
    for (n, &(_, map)) in places.iter().enumerate() {
        let n = n as u64 + 1;
        sim.store_mut()
            .insert(bench_character(n, map, walkable_cell(&content, map)));
    }
    let idle = u64::from(content.world().map_idle_seconds()) * 1000;
    let cycle = |sim: &mut Simulator| -> usize {
        let mut sessions = Vec::new();
        for (n, &(channel, _)) in places.iter().enumerate() {
            let n = n as u64 + 1;
            sessions.push(
                sim.enter(Login {
                    account: AccountId::new(n),
                    role: Role::Player,
                    character: CharacterId::new(n),
                    channel,
                    region: Region::English,
                })
                .unwrap(),
            );
        }
        let warm = sim.shard(0).unwrap().world().instance_count();
        assert_eq!(warm, places.len(), "every map of every channel warm");
        for session in sessions {
            sim.disconnect(session).unwrap();
        }
        sim.advance(idle + 1_000).unwrap();
        assert_eq!(
            sim.shard(0).unwrap().world().instance_count(),
            0,
            "every instance wound down"
        );
        sim.shard(0).unwrap().world().heap_bytes()
    };
    let first = cycle(&mut sim);
    let second = cycle(&mut sim);
    report("idle_out_instances", places.len() as f64);
    check("idle_out_residue_bytes", second.saturating_sub(first) as f64).unwrap();
}

/// The time of one walk-shaped packet through the shard (parse, dispatch, `mv` to nine others, flush), in a release
/// build: the stand-in for plan §11's "client packet, parse and dispatch ≤ 2 µs" until instruction counts run (they need
/// valgrind on the runner). Nightly, `xtask bench`.
#[test]
#[ignore = "a timing: run optimised, with `xtask bench`"]
fn bench_packet_dispatch() {
    let mut bench = StepBench::new(synthetic_content(), 10, TOWN, SQUARE).unwrap();
    let a = format!("{BENCH_MV} 13 6 1 11");
    let b = format!("{BENCH_MV} 12 6 1 11");
    for n in 0..10_000u64 {
        bench.send(1 + n % 10, &[if n % 2 == 0 { &a } else { &b }]);
    }
    let rounds = 200_000u64;
    let started = std::time::Instant::now();
    for n in 0..rounds {
        bench.send(1 + n % 10, &[if n % 2 == 0 { &a } else { &b }]);
    }
    let per_packet = started.elapsed().as_nanos() as f64 / rounds as f64;
    check("packet_dispatch_ns", per_packet.round()).unwrap();
}
