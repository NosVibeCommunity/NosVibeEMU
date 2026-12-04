//! `docs/spec/combat/effects.md` is generated from the table: it must be current, and its counts are the table's.

use effects::catalogue::{DOCUMENT, kind_counts, render, splice};

/// The committed spec, read at compile time (the crate does no I/O, even in tests).
fn document() -> String {
    include_str!("../../../docs/spec/combat/effects.md").to_owned()
}

#[test]
fn the_spec_is_current() {
    let document = document();
    let current = splice(&document, &render()).expect("the spec has its markers");
    assert!(
        current == document,
        "{DOCUMENT} is stale: run `cargo run -p effects --example catalogue`"
    );
}

/// The counts per kind the spec states are the table's.
#[test]
fn the_counts_per_kind_match_the_spec() {
    let document = document();
    for kind in ["stat", "damage", "proc", "state", "special", "inert"] {
        let (x1, x2) = kind_counts(kind);
        let line = format!("| {kind} | {x1} | {x2} | {} |", x1 + x2);
        assert!(document.contains(&line), "{DOCUMENT} does not state `{line}`");
    }
}
