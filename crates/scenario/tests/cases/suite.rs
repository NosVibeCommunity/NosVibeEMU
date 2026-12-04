//! The ladder's second rung inside `xtask check`: every scenario of `scenarios/` runs twice in the simulator, the two
//! transcripts equal and equal to the golden file (plan §15.5), and the API's generated files are current.

use crate::support::{content, root};
use scenario::runner::{Golden, Outcome, discover, first_difference, run_simulated};

#[test]
fn every_scenario_passes_twice_in_the_simulator_with_its_golden_transcript() {
    let suite = discover(&[root().join("scenarios")]).unwrap();
    assert!(!suite.scenarios.is_empty());
    let content = content();
    let folder = root().join("synthetic-content");
    let failed: Vec<String> = suite
        .scenarios
        .iter()
        .filter_map(
            |scenario| match run_simulated(&suite, scenario, &content, &folder, Golden::Check) {
                Outcome::Pass => None,
                Outcome::Fail(why) => Some(format!("{}: {why}", scenario.name)),
            },
        )
        .collect();
    assert!(failed.is_empty(), "{}", failed.join("\n"));
}

#[test]
fn the_api_types_and_document_are_written_from_the_table() {
    let stale = scenario::docs::stale(&root());
    assert!(
        stale.is_empty(),
        "not current: {stale:?}; run `cargo run -p scenario -- api`"
    );
}

#[test]
fn scenarios_are_found_under_the_folder_with_fixtures_by_name() {
    let suite = discover(&[
        root().join("scenarios/presence/leaving.luau"),
        root().join("scenarios/presence"),
    ])
    .unwrap();
    assert_eq!(suite.root, root().join("scenarios").canonicalize().unwrap());
    let names: Vec<&str> = suite.scenarios.iter().map(|s| s.name.as_str()).collect();
    assert!(names.contains(&"presence/leaving"), "{names:?}");
    assert_eq!(
        names.iter().filter(|n| **n == "presence/leaving").count(),
        1,
        "a script found twice runs once"
    );
    assert!(names.windows(2).all(|w| w[0] < w[1]), "in name order: {names:?}");
    // The type definitions are not a scenario.
    let all = discover(&[root().join("scenarios")]).unwrap();
    assert!(all.scenarios.iter().all(|s| s.name != "api.d" && s.name != "api"));
}

#[test]
fn two_texts_differ_at_their_first_different_line() {
    assert_eq!(first_difference("a\nb\n", "a\nb\n"), None);
    assert_eq!(first_difference("a\nb\n", "a\nc\n").unwrap(), "line 2: `b` | `c`");
    assert_eq!(first_difference("a\n", "a\nb\n").unwrap(), "line 2: `(end)` | `b`");
}
