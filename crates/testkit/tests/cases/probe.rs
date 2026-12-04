//! The probe of live reload (`docs/spec/content/reload.md` §7, D47): every part changed and rolled back on the
//! synthetic content (every pull request), and on the full content (`NOSVIBE_FULL_CONTENT`, nightly).

use content::Content;
use content::reload::ContentPart;
use std::path::Path;
use std::sync::Arc;
use testkit::probe::{Case, run};

fn synthetic() -> Arc<Content> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content");
    Arc::new(content::load(&root).expect("the synthetic content loads"))
}

#[test]
fn the_probe_passes_on_the_synthetic_content() {
    let report = run(&synthetic(), 1).unwrap_or_else(|failure| panic!("{failure}"));
    let cases: Vec<Case> = report.cases.iter().map(|case| case.case).collect();
    assert_eq!(cases, testkit::probe::cases());
    for case in &report.cases {
        for stage in [&case.change, &case.rollback] {
            assert!(!stage.parts.is_empty(), "{:?}", case.case);
            assert!(stage.reads.iter().all(|&(_, _, reads)| reads > 0), "{case:?}");
        }
    }
    // The reconcilers the table names ran (`reload.md` §5): the grid's, the portals', the base speed's.
    let ran = |part: ContentPart| {
        report
            .cases
            .iter()
            .find(|case| case.case == Case::Part(part))
            .map(|case| case.change.reconciled.clone())
            .unwrap_or_default()
    };
    assert!(
        ran(ContentPart::MapGrid)
            .iter()
            .any(|&(s, p, n)| s == "engine" && p == ContentPart::MapGrid && n > 0)
    );
    assert!(
        ran(ContentPart::Portals)
            .iter()
            .any(|&(s, p, n)| s == "portals" && p == ContentPart::Portals && n > 0)
    );
    assert!(
        ran(ContentPart::BaseSpeed)
            .iter()
            .any(|&(s, _, n)| s == "engine" && n > 0)
    );
    assert!(
        ran(ContentPart::WorldSettings).is_empty(),
        "no reader reconciles the settings"
    );
}

/// The probe is deterministic: the same seed gives the same report.
#[test]
fn the_probe_runs_the_same_twice() {
    let content = synthetic();
    assert_eq!(run(&content, 3).unwrap(), run(&content, 3).unwrap());
}

/// The full content in `NOSVIBE_FULL_CONTENT` (the nightly sets it; `/srv/nosvibe/content` on the build machine).
#[test]
#[ignore = "needs the full content (NOSVIBE_FULL_CONTENT); the nightly runs it"]
fn the_probe_passes_on_the_full_content() {
    let root = std::env::var_os("NOSVIBE_FULL_CONTENT").expect("NOSVIBE_FULL_CONTENT names the full content folder");
    let content = Arc::new(content::load(Path::new(&root)).unwrap_or_else(|e| panic!("the full content: {e}")));
    let report = run(&content, 1).unwrap_or_else(|failure| panic!("{failure}"));
    assert_eq!(report.cases.len(), testkit::probe::cases().len());
}

content::declare_reads!(
    struct Idle {
        MapAttributes: ReadAtUse,
    }
);

/// Declares the map attributes and never reads them.
fn idle(r: &mut game_api::Registrar<'_>) {
    r.reads::<Idle>();
}

content::declare_reads!(
    struct Wiping {
        Portals: Reconcile,
    }
);

/// Reconciles the portals by clearing every map they changed on, without drawing them again.
fn wiping(r: &mut game_api::Registrar<'_>) {
    r.reads::<Wiping>();
    r.reconcile(
        ContentPart::Portals,
        |ctx, _, instance| {
            let _ = ctx.view::<Wiping>().portals_on(ids::MapId::new(0)).len();
            ctx.broadcast(game_api::Audience::Instance(instance), &packets::world::MapClear);
        },
        None,
    );
}

/// The probe catches a reader it never sees read (a declaration wider than the code) and a reconciler that leaves
/// the clients wrong: it is not vacuous.
#[test]
fn the_probe_catches_an_unread_declaration_and_a_reconciler_that_leaves_the_clients_wrong() {
    let failure = testkit::probe::run_with(&synthetic(), 1, &[("idle", idle), ("wiping", wiping)]).unwrap_err();
    let has = |needle: &str| failure.problems.iter().any(|problem| problem.contains(needle));
    assert!(
        has("MapAttributes, change, reader not exercised: idle never read MapAttributes"),
        "{failure}"
    );
    assert!(
        has("Portals, change, after the reconcile:") && has("the client drew []"),
        "{failure}"
    );
    assert!(!has("WorldSettings"), "the other parts pass: {failure}");
}
