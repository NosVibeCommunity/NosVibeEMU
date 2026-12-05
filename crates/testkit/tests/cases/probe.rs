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
    // The reconcilers the table names ran (`reload.md` §5): the grid's, the portals', the stats system's.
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
    // The stats system's, for every part a sheet derives from (the base speed's included, D70).
    for part in [
        ContentPart::ItemStats,
        ContentPart::Shells,
        ContentPart::Runes,
        ContentPart::Cellons,
        ContentPart::Skills,
        ContentPart::Tattoos,
        ContentPart::BaseStats,
        ContentPart::BaseSpeed,
    ] {
        assert!(
            ran(part).iter().any(|&(s, p, n)| s == "stats" && p == part && n > 0),
            "{part:?}: {:?}",
            ran(part)
        );
    }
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

/// The probe's count check: the one-item expectation is the whole-shard reconcilers' by kind, not anyone's who queued
/// one item (council P3A).
#[test]
fn the_reconcile_counts_are_checked_against_each_reconcilers_scope() {
    use content::reload::ContentPart;
    use shard::{ReconcileCount, ReconcileScope};
    use testkit::probe::count_problems;
    let count = |part, queued, ran| ReconcileCount {
        system: "engine",
        part,
        queued,
        ran,
    };
    // The grid's reconciler queued one item for two instances due.
    let under = count_problems(&count(ContentPart::MapGrid, 1, 1), ReconcileScope::Instances, 2);
    assert_eq!(under.len(), 1, "{under:?}");
    // The base speed queued one per instance.
    let per_instance = count_problems(&count(ContentPart::BaseSpeed, 3, 3), ReconcileScope::Shard, 3);
    assert_eq!(per_instance.len(), 1, "{per_instance:?}");
    // Fewer ran than queued.
    assert_eq!(
        count_problems(&count(ContentPart::MapGrid, 2, 1), ReconcileScope::Instances, 2).len(),
        1
    );
    assert!(count_problems(&count(ContentPart::MapGrid, 2, 2), ReconcileScope::Instances, 2).is_empty());
    assert!(count_problems(&count(ContentPart::BaseSpeed, 1, 1), ReconcileScope::Shard, 3).is_empty());
    // The engine's links are the shard's own; its grid is per instance (the base speed is the stats system's, per
    // instance, since task 4.7).
    let scopes: Vec<_> = shard::engine_reconcilers().collect();
    assert_eq!(
        scopes,
        [
            (ContentPart::MapGrid, ReconcileScope::Instances),
            (ContentPart::MapAttributes, ReconcileScope::Shard),
        ]
    );
}

/// The probe checks which instances each reconciler ran on, not only how many: an item run twice on one instance and
/// none on another touched one adds up the same (council P3A r2).
#[test]
fn the_reconcile_items_are_checked_instance_by_instance() {
    use content::reload::ContentPart;
    use shard::ReconcileScope;
    use testkit::probe::item_problems;
    let mut world = world::World::new();
    let channel = ids::ChannelId::new(1);
    let (town, _) = world.open_base_instance(channel, ids::MapId::new(1), world::GameTime::ZERO);
    let (field, _) = world.open_base_instance(channel, ids::MapId::new(2), world::GameTime::ZERO);
    let check = |ran: &[Option<world::MapInstanceId>]| {
        item_problems(
            "portals",
            ContentPart::Portals,
            ReconcileScope::Instances,
            &[town, field],
            ran,
        )
    };
    assert!(check(&[Some(town), Some(field)]).is_empty());
    assert!(check(&[Some(field), Some(town)]).is_empty(), "in any order");
    // Twice on the town (an item dispatched twice), never on the warm field: the counts are right, the items not.
    let twice = check(&[Some(town), Some(town)]);
    assert_eq!(twice.len(), 2, "{twice:?}");
    assert!(twice.iter().any(|p| p.contains("ran 2 times")), "{twice:?}");
    assert!(twice.iter().any(|p| p.contains("did not run on")), "{twice:?}");
    // On an instance it was not due on.
    assert_eq!(check(&[Some(town), Some(field), None]).len(), 1);
    // A reconciler of the whole shard runs once, on no instance.
    let speed = |ran: &[Option<world::MapInstanceId>]| {
        item_problems("engine", ContentPart::BaseSpeed, ReconcileScope::Shard, &[town], ran)
    };
    assert!(speed(&[None]).is_empty());
    assert_eq!(speed(&[Some(town)]).len(), 1);
    assert_eq!(speed(&[None, None]).len(), 1);
}
