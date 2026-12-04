//! The instruction count of one walk-shaped packet through a warm shard (plan §11: "instruction counts of the `walk`
//! path"; `docs/spec/toolkit/budgets.md` §4): the inbound queue, the header lookup, the bench system's handler, the
//! player moved, `mv` written once and appended to the nine others of its map, the flush and the host's take. The
//! same step `packet_dispatch_ns` times, counted by callgrind instead of the wall clock, so a noisy night does not
//! move it. Movement's own `walk` replaces the bench system's packet once batch B joins.

use content::{CellPos, Content};
use iai_callgrind::{library_benchmark, library_benchmark_group, main};
use ids::MapId;
use std::hint::black_box;
use std::sync::Arc;
use testkit::budgets::{BENCH_MV, StepBench};

/// The packet counted: player 1 moves one cell east (the warm-up leaves it on the cell before).
const LINE: &str = "bench_mv 13 6 1 11";
/// The packet of the warm-up's other half.
const BACK: &str = "bench_mv 12 6 1 11";

/// Ten players on the synthetic town, every buffer, table and timer warm (as `budgets.rs` warms the same harness),
/// player 1 back on (12, 6).
fn warm_shard() -> StepBench {
    assert!(LINE.starts_with(BENCH_MV) && BACK.starts_with(BENCH_MV));
    let folder = concat!(env!("CARGO_MANIFEST_DIR"), "/../synthetic-content");
    let content: Arc<Content> = Arc::new(content::load(std::path::Path::new(folder)).expect("the synthetic content"));
    let mut bench = StepBench::new(content, 10, MapId::new(1), CellPos::new(12, 6)).expect("the game's systems");
    for n in 0..200_u64 {
        bench.send(1 + n % 10, &[if n % 20 < 10 { LINE } else { BACK }]);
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

library_benchmark_group!(name = dispatch; benchmarks = packet_dispatch);
main!(library_benchmark_groups = dispatch);
