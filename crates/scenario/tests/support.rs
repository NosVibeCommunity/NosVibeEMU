//! The repository's folders and small scripts run in the simulator.

use scenario::backend::sim::SimBackend;
use std::path::PathBuf;
use std::sync::{Arc, OnceLock};

/// The workspace's root.
pub fn root() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..")
}

/// The synthetic content, loaded once.
pub fn content() -> Arc<content::Content> {
    static CONTENT: OnceLock<Arc<content::Content>> = OnceLock::new();
    Arc::clone(CONTENT.get_or_init(|| {
        Arc::new(content::load(&root().join("synthetic-content")).expect("the synthetic content loads"))
    }))
}

/// Runs `source` in the simulator with the repository's fixtures; its transcript, or its failure.
pub fn simulate(source: &str) -> Result<String, String> {
    let backend = SimBackend::new(content(), None).expect("the game's systems register");
    scenario::runner::run_script("test", source, &root().join("scenarios/fixtures"), Box::new(backend))
        .map(Option::unwrap_or_default)
}

/// Runs `source` and expects it to fail with a message holding `part`.
#[track_caller]
pub fn fails_with(source: &str, part: &str) {
    match simulate(source) {
        Ok(_) => panic!("the script passed; expected a failure with `{part}`"),
        Err(error) => assert!(error.contains(part), "expected `{part}` in: {error}"),
    }
}
