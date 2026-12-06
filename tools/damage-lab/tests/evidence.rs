//! The recorded evidence (`evidence/combat/`) against the formula in use: what `xtask check` runs through
//! `damage-lab check`, pinned here so a change of the pipeline or of a default shows which observations it moves.

use std::path::Path;

use content::Formula;
use damage_lab::case::Source;
use damage_lab::check::{evidence_files, read_formula, run};

fn root() -> &'static Path {
    Path::new(concat!(env!("CARGO_MANIFEST_DIR"), "/../.."))
}

/// The synthetic content's `formula.toml` is the code's defaults: the evidence speaks of one formula.
#[test]
fn the_synthetic_formula_is_the_defaults() {
    let formula = read_formula(&root().join("synthetic-content/formula.toml")).expect("formula.toml");
    assert_eq!(formula, Formula::default());
}

/// Every observation runs; every `game`, `video` and `wiki` observation is explained; the calculator observations
/// the formula in use misses are the structure questions and the conflict of `damage.md` §8, no others.
#[test]
fn the_formula_in_use_explains_the_evidence() {
    let files = evidence_files(&root().join("evidence/combat")).expect("the evidence");
    let lines = run(&files, &Formula::default());
    assert!(lines.len() > 50, "the evidence is there");
    let mut missed = Vec::new();
    for line in &lines {
        assert!(line.ours.is_ok(), "{}: {:?}", line.name, line.ours);
        if !line.passed() {
            assert_eq!(line.source, Source::Calculator, "{} is not explained", line.name);
            missed.push(line.name.as_str());
        }
    }
    assert_eq!(
        missed,
        [
            "attack_pct_and_soft_1001",
            "attack_pct_and_soft_1014",
            "self_cast_skill_effects_count",
            "upgrade_11",
        ]
    );
}
