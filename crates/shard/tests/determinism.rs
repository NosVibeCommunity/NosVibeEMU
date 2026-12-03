//! The same messages at the same times with the same seed give the same bytes (`AGENTS.md` §1.6).

use crate::support::{FIELD, Harness, TOWN, cell};
use shard::Outbound;
use std::collections::BTreeMap;

/// A session with random placements, map changes to random cells, saves, a fault and timers.
fn run(seed: u64) -> (BTreeMap<u64, Vec<String>>, Vec<Outbound>) {
    let mut h = Harness::new(crate::support::content(), crate::support::registry(), seed);
    h.enter(1, TOWN, cell(2, 1)); // Blocked: a random cell.
    h.enter(2, TOWN, cell(2, 1));
    h.enter(3, FIELD, cell(0, 0));
    h.send(1, &["go 2", "walk 1 1", "later 30"]);
    h.send(2, &["go 6", "go 1"]);
    h.advance_to(40);
    h.send(3, &["boom"]);
    h.send(2, &["go 2"]);
    h.advance_to(400_000);
    for n in 1..=3 {
        h.exit(n);
    }
    (h.received, h.outbound)
}

#[test]
fn two_runs_with_the_same_seed_are_identical() {
    let first = run(42);
    let second = run(42);
    assert_eq!(first, second);
    assert!(
        first.0.values().map(Vec::len).sum::<usize>() > 20,
        "the run did something"
    );
}

#[test]
fn another_seed_draws_other_cells() {
    // Random cells are the only seed-dependent part; over a few seeds, some must differ from seed 42's.
    let base = run(42);
    assert!((1..6).any(|seed| run(seed) != base));
}
