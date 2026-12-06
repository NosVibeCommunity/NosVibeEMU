//! Instruction counts of one packet through a warm shard (plan §11: "instruction counts of the `walk` path";
//! `docs/spec/toolkit/budgets.md` §4), the steps `packet_dispatch_ns` and `walk_dispatch_ns` time, counted by
//! callgrind instead of the wall clock, so a noisy night does not move them:
//!
//! - `packet_dispatch`: the bench system's walk-shaped packet: the inbound queue, the header lookup, the handler, the
//!   player moved, `mv` written once and appended to the nine others of its map, the flush and the host's take;
//! - `walk_dispatch`: movement's own `walk` on the same path, with its checks (speed, cell, distance) and the walker's
//!   `cond`;
//! - `equip_dispatch`: a `wear` with a swap by a geared player (task 4.7, D71): the equip rules, the move, the item
//!   events, the stat sheet's rebuild, `ivn`, `equip`, `eq` to the map and `sc`;
//! - `hit_pipeline`: one hit of the damage pipeline, player → monster, full gear, trace off (phase 5 D102;
//!   `testkit::budgets::HitBench`).

use content::{CellPos, Content};
use iai_callgrind::{library_benchmark, library_benchmark_group, main};
use ids::MapId;
use std::hint::black_box;
use std::sync::Arc;
use testkit::budgets::{BENCH_MV, HitBench, StepBench, WALK_BACK, WALK_EAST, WEAR_SWAP};

/// The packet counted: player 1 moves one cell east (the warm-up leaves it on the cell before).
const LINE: &str = "bench_mv 13 6 1 11";
/// The packet of the warm-up's other half.
const BACK: &str = "bench_mv 12 6 1 11";

/// The synthetic content.
fn synthetic() -> Arc<Content> {
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../synthetic-content");
    Arc::new(content::load(std::path::Path::new(folder)).expect("the synthetic content"))
}

/// Ten players on the synthetic town, every buffer, table and timer warm with 200 packets alternating `there` and
/// `back` (as `budgets.rs` warms the same harness), player 1 back on (12, 6).
fn warmed(there: &str, back: &str) -> StepBench {
    let mut bench = StepBench::new(synthetic(), 10, MapId::new(1), CellPos::new(12, 6)).expect("the game's systems");
    for n in 0..200_u64 {
        bench.send(1 + n % 10, &[if n % 20 < 10 { there } else { back }]);
    }
    bench
}

/// [`warmed`] with the bench system's packet.
fn warm_shard() -> StepBench {
    assert!(LINE.starts_with(BENCH_MV) && BACK.starts_with(BENCH_MV));
    warmed(LINE, BACK)
}

/// [`warmed`] with movement's `walk`.
fn warm_walks() -> StepBench {
    warmed(WALK_EAST, WALK_BACK)
}

/// Ten geared players on the synthetic town, each having swapped its main weapon 20 times, player 1 with its shell
/// and rune weapon worn.
fn warm_wears() -> StepBench {
    let mut bench =
        StepBench::geared(synthetic(), 10, MapId::new(1), CellPos::new(12, 6)).expect("the game's systems");
    for n in 0..200_u64 {
        bench.send(1 + n % 10, &[WEAR_SWAP]);
    }
    bench
}

// One packet, one step. The shard is handed back so that dropping it is not counted. (A plain comment: the
// harness's attribute takes no doc comment.)
#[library_benchmark]
#[bench::walk_shaped(setup = warm_shard)]
fn packet_dispatch(mut bench: StepBench) -> StepBench {
    bench.send(1, &[black_box(LINE)]);
    bench
}

// One accepted walk of player 1, one cell east: its checks, `cond` to it, `mv` to the nine others.
#[library_benchmark]
#[bench::accepted(setup = warm_walks)]
fn walk_dispatch(mut bench: StepBench) -> StepBench {
    bench.send(1, &[black_box(WALK_EAST)]);
    bench
}

// One `wear` of player 1 with a swap: its main weapon for the spare in its pocket.
#[library_benchmark]
#[bench::swap(setup = warm_wears)]
fn equip_dispatch(mut bench: StepBench) -> StepBench {
    bench.send(1, &[black_box(WEAR_SWAP)]);
    bench
}

/// The hit bench, warm: 200 hits drawn.
fn warm_hits() -> HitBench {
    let mut bench = HitBench::new(synthetic());
    for _ in 0..200 {
        black_box(bench.hit());
    }
    bench
}

// One hit of the pipeline with tracing off: the procs rolled, the stages, the outcome.
#[library_benchmark]
#[bench::geared(setup = warm_hits)]
fn hit_pipeline(mut bench: HitBench) -> HitBench {
    black_box(bench.hit());
    bench
}

library_benchmark_group!(
    name = dispatch;
    benchmarks = packet_dispatch, walk_dispatch, equip_dispatch, hit_pipeline
);
main!(library_benchmark_groups = dispatch);
