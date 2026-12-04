//! The versions a server keeps (`docs/spec/content/reload.md` §1, decision D43): numbers, retention, pins, the staged
//! dry run, rollback and the development overlay.

use crate::support::{base_speed, synthetic, synthetic_root};
use content::reload::ContentKind;
use content::{ChangeSet, Content, ContentVersion, Origin, PlanId, RollbackError, StageError, Versions};
use ids::Class;
use std::sync::Arc;

/// A change of a mage's base speed to `speed`.
fn mage(content: &Content, speed: u8) -> ChangeSet {
    let world = String::from_utf8(content.source().file("world.toml").unwrap().to_vec()).unwrap();
    let old = format!("mage = {}", base_speed(content, Class::Mage));
    let mut changes = ChangeSet::new();
    changes.write(
        "world.toml",
        world.replace(&old, &format!("mage = {speed}")).into_bytes(),
    );
    changes
}

/// Commits a mage speed.
fn commit(versions: &mut Versions, speed: u8, at_ms: u64) -> Arc<Content> {
    let prepared = versions.prepare(mage(versions.current(), speed)).unwrap();
    versions
        .commit(prepared, Origin::Apply, at_ms, ChangeSet::new())
        .unwrap()
        .content
}

fn numbers(versions: &Versions) -> Vec<(u64, bool)> {
    versions
        .list()
        .iter()
        .map(|info| (info.version.get(), info.retained))
        .collect()
}

#[test]
fn versions_are_numbered_in_order_and_the_last_ones_retained() {
    let mut versions = Versions::new(synthetic(), Origin::Start, 0, 3);
    for (speed, at) in [(12, 10), (11, 20), (10, 30)] {
        commit(&mut versions, speed, at);
    }
    assert_eq!(versions.current().version(), ContentVersion::new(4));
    // The current one and two before it.
    assert_eq!(numbers(&versions), [(4, true), (3, true), (2, true)]);
    let info = versions.list()[1];
    assert_eq!((info.origin, info.at_ms), (Origin::Apply, 20));
    assert!(versions.get(ContentVersion::FIRST).is_none());

    // A pinned version stays reachable until its last holder lets it go.
    let pinned = versions.get(ContentVersion::new(2)).unwrap();
    commit(&mut versions, 9, 40);
    assert_eq!(numbers(&versions), [(5, true), (4, true), (3, true), (2, false)]);
    assert!(Arc::ptr_eq(&versions.get(ContentVersion::new(2)).unwrap(), &pinned));
    drop(pinned);
    commit(&mut versions, 8, 50);
    assert_eq!(numbers(&versions), [(6, true), (5, true), (4, true)]);
    versions.set_retain(1);
    assert_eq!(numbers(&versions), [(6, true)]);
}

/// A dry run is kept while the version it was prepared against is current; then it is stale. It is taken only when
/// committed: a plan still shared stays staged.
#[test]
fn a_staged_plan_commits_only_against_its_version() {
    let mut versions = Versions::new(synthetic(), Origin::Start, 0, 8);
    let prepared = Arc::new(versions.prepare(mage(versions.current(), 12)).unwrap());
    let plan = versions.stage(prepared, ChangeSet::new());
    assert_eq!(versions.staged().map(|(id, _)| id), Some(plan));
    let other = PlanId::new(plan.get() + 1);
    assert_eq!(versions.staged_plan(other).unwrap_err(), StageError::Unknown(other));
    assert_eq!(
        versions.commit_staged(other, Origin::Apply, 1).unwrap_err(),
        StageError::Unknown(other)
    );
    // Shown to a shard that still holds it: not committed, still staged.
    let shown = versions.staged_plan(plan).unwrap();
    assert_eq!(
        versions.commit_staged(plan, Origin::Apply, 1).unwrap_err(),
        StageError::Held(plan)
    );
    assert_eq!(versions.staged().map(|(id, _)| id), Some(plan));
    drop(shown);
    let committed = versions.commit_staged(plan, Origin::Apply, 1).unwrap();
    assert_eq!(committed.diff.base_speed(), [Class::Mage]);
    assert_eq!(committed.changes.len(), 1);
    assert_eq!(
        versions.commit_staged(plan, Origin::Apply, 1).unwrap_err(),
        StageError::Unknown(plan)
    );

    // Prepared against version 2, then version 3 is committed: stale, and nothing changes.
    let old = versions.prepare(mage(versions.current(), 11)).unwrap();
    let prepared = Arc::new(versions.prepare(mage(versions.current(), 10)).unwrap());
    let staged = versions.stage(prepared, ChangeSet::new());
    commit(&mut versions, 9, 2);
    assert!(versions.staged().is_none());
    assert_eq!(versions.staged_plan(staged).unwrap_err(), StageError::Unknown(staged));
    let error = versions.commit(old, Origin::Apply, 3, ChangeSet::new()).unwrap_err();
    assert_eq!(
        error,
        StageError::Stale {
            prepared_against: Some(ContentVersion::new(2)),
            current: ContentVersion::new(3)
        }
    );
    assert_eq!(versions.current().version(), ContentVersion::new(3));

    // A staged plan can be dropped.
    let prepared = Arc::new(versions.prepare(mage(versions.current(), 8)).unwrap());
    let plan = versions.stage(prepared, ChangeSet::new());
    assert!(versions.drop_staged());
    assert!(!versions.drop_staged());
    assert_eq!(versions.staged_plan(plan).unwrap_err(), StageError::Unknown(plan));
}

/// The overlay laid and the one the current version holds are apart: laying one changes what an apply changes, not
/// what a reload that keeps the applied one changes; a commit records the overlay it was made with, a rollback brings
/// back its target's.
#[test]
fn the_overlay_laid_is_not_the_overlay_applied() {
    let mut versions = Versions::new(synthetic(), Origin::Start, 0, 8);
    let folder = content::read_folder(&synthetic_root()).unwrap();
    let laid = mage(versions.current(), 12);
    versions.add_overlay(&laid);
    assert!(versions.applied_overlay().is_empty());
    assert_eq!(versions.changes_from(&folder).len(), 1);
    let applied = Versions::changes_with(versions.current(), &folder, versions.applied_overlay());
    assert!(applied.is_empty(), "the overlay laid is not applied yet");
    let prepared = versions.prepare(versions.changes_from(&folder)).unwrap();
    versions.commit(prepared, Origin::Apply, 1, laid.clone()).unwrap();
    assert_eq!(versions.applied_overlay(), &laid);
    // Cleared but not applied: the applied one stays until the next apply.
    versions.clear_overlay();
    assert_eq!(versions.applied_overlay(), &laid);
    assert!(Versions::changes_with(versions.current(), &folder, versions.applied_overlay()).is_empty());
    let prepared = versions.prepare(versions.changes_from(&folder)).unwrap();
    versions.commit(prepared, Origin::Apply, 2, ChangeSet::new()).unwrap();
    assert!(versions.applied_overlay().is_empty());
    // Back to version 2: its overlay comes back with it.
    let rollback = versions.rollback(ContentVersion::new(2)).unwrap();
    assert_eq!(rollback.overlay(), &laid);
    let prepared = rollback.prepare().unwrap();
    let overlay = rollback.overlay().clone();
    versions
        .commit(
            prepared,
            Origin::Rollback {
                to: ContentVersion::new(2),
            },
            3,
            overlay,
        )
        .unwrap();
    assert_eq!(versions.applied_overlay(), &laid);
}

/// D43: a rollback is a new version with the old one's files, digest and tables.
#[test]
fn a_rollback_is_a_new_version_with_the_old_ones_digest_and_tables() {
    let mut versions = Versions::new(synthetic(), Origin::Start, 0, 8);
    let first = Arc::clone(versions.current());
    commit(&mut versions, 12, 1);
    commit(&mut versions, 11, 2);
    let prepared = versions.prepare_rollback(ContentVersion::FIRST).unwrap();
    assert_eq!(
        prepared.changes().iter().map(|(path, _)| path).collect::<Vec<_>>(),
        ["world.toml"]
    );
    let back = versions
        .commit(
            prepared,
            Origin::Rollback {
                to: ContentVersion::FIRST,
            },
            3,
            ChangeSet::new(),
        )
        .unwrap()
        .content;
    assert_eq!(back.version(), ContentVersion::new(4));
    assert_eq!(back.digest(), first.digest());
    for kind in [ContentKind::Map, ContentKind::Portal, ContentKind::World] {
        assert!(back.shares_table_with(&first, kind), "{kind:?}");
    }
    assert_eq!(
        versions.prepare_rollback(ContentVersion::new(99)).unwrap_err(),
        RollbackError::NotRetained(ContentVersion::new(99))
    );
}

/// The overlay lays files over the folder's until cleared; clearing it brings the folder's back at the next apply.
#[test]
fn the_overlay_lays_files_over_the_folder() {
    let mut versions = Versions::new(synthetic(), Origin::Start, 0, 8);
    let folder = content::read_folder(&synthetic_root()).unwrap();
    assert!(versions.changes_from(&folder).is_empty());
    versions.add_overlay(&mage(versions.current(), 12));
    let mut hidden = ChangeSet::new();
    hidden.remove("portals/portals.toml");
    versions.add_overlay(&hidden);
    let changes = versions.changes_from(&folder);
    assert_eq!(
        changes
            .iter()
            .map(|(path, bytes)| (path, bytes.is_some()))
            .collect::<Vec<_>>(),
        [("portals/portals.toml", false), ("world.toml", true)]
    );
    let prepared = versions.prepare(changes).unwrap();
    versions.commit(prepared, Origin::Apply, 1, ChangeSet::new()).unwrap();
    assert_eq!(base_speed(versions.current(), Class::Mage), 12);
    assert!(versions.changes_from(&folder).is_empty(), "the overlay is applied");
    assert_eq!(versions.overlay().len(), 2);

    versions.clear_overlay();
    let back = versions.changes_from(&folder);
    assert_eq!(
        back.iter().map(|(path, _)| path).collect::<Vec<_>>(),
        ["portals/portals.toml", "world.toml"]
    );
    let prepared = versions.prepare(back).unwrap();
    let committed = versions.commit(prepared, Origin::Apply, 2, ChangeSet::new()).unwrap();
    assert_eq!(
        committed.content.digest(),
        versions.get(ContentVersion::FIRST).unwrap().digest()
    );
}

/// A grid no map of the folder uses is not read (`format.md` §1); a map the overlay draws on it reads it.
#[test]
fn only_the_grids_the_candidates_maps_use_are_read() {
    let folder = content::read_folder(&synthetic_root()).unwrap();
    assert!(folder.get("grids/6.bin").is_none(), "no map uses grid 6");
    assert!(folder.get("grids/2.bin").is_some());
    let versions = Versions::new(synthetic(), Origin::Start, 0, 8);
    assert!(versions.current().source().file("grids/6.bin").is_none());

    // The overlay draws the field on grid 6: the candidate's maps use it, so it is read.
    let maps = String::from_utf8(folder.get("maps/maps.toml").unwrap().unwrap().to_vec()).unwrap();
    let mut overlay = ChangeSet::new();
    overlay.write(
        "maps/maps.toml",
        maps.replace("id = 2\n", "id = 2\nclient_map = 6\n").into_bytes(),
    );
    let under = content::read_folder_under(&synthetic_root(), &overlay).unwrap();
    assert!(under.get("grids/6.bin").is_some());
    let mut versions = versions;
    versions.add_overlay(&overlay);
    let prepared = versions.prepare(versions.changes_from(&under)).unwrap();
    assert!(prepared.content().source().file("grids/6.bin").is_some());
}

/// A rollback shares the target's files with its tables: a grid's bytes are one allocation (council P3A).
#[test]
fn a_rollback_shares_the_targets_grid_bytes_with_its_tables() {
    let mut versions = Versions::new(synthetic(), Origin::Start, 0, 8);
    let first = Arc::clone(versions.current());
    let original = first.source().file("grids/1.bin").unwrap().to_vec();
    // The town's grid changed, then restored with fresh bytes and a portal edited.
    let mut blocked = original.clone();
    blocked[content::Grid::HEADER_LEN] |= content::CellFlags::NOT_WALKABLE;
    let mut changes = ChangeSet::new();
    changes.write("grids/1.bin", blocked);
    let prepared = versions.prepare(changes).unwrap();
    versions.commit(prepared, Origin::Apply, 1, ChangeSet::new()).unwrap();
    let portals = String::from_utf8(first.source().file("portals/portals.toml").unwrap().to_vec()).unwrap();
    let mut changes = ChangeSet::new();
    changes.write("grids/1.bin", original).write(
        "portals/portals.toml",
        portals.replacen("x = 22\ny = 6", "x = 21\ny = 6", 1).into_bytes(),
    );
    let prepared = versions.prepare(changes).unwrap();
    versions.commit(prepared, Origin::Apply, 2, ChangeSet::new()).unwrap();

    let prepared = versions.prepare_rollback(ContentVersion::FIRST).unwrap();
    let back = versions
        .commit(
            prepared,
            Origin::Rollback {
                to: ContentVersion::FIRST,
            },
            3,
            ChangeSet::new(),
        )
        .unwrap()
        .content;
    assert!(back.shares_table_with(&first, ContentKind::Map));
    assert!(Arc::ptr_eq(
        back.source().file("grids/1.bin").unwrap(),
        first.source().file("grids/1.bin").unwrap()
    ));
    // Nothing of it is its own but the map of its files: the memory estimate sees one allocation per grid.
    assert_eq!(back.unshared_bytes(&first), first.unshared_bytes(&first));
    assert_eq!(back.heap_bytes(), first.heap_bytes());
}

/// An overlay's removal of a path outside the folder, or of a file of the wrong kind in one of its folders, reaches
/// `prepare` through `changes_from` and is refused as a write of it is (council P3A r2).
#[test]
fn an_overlay_removal_of_a_bad_path_is_refused() {
    let folder = content::read_folder(&synthetic_root()).unwrap();
    for (bad, reason) in [
        ("../secret", content::Reason::BadPath),
        ("maps/sub/a.toml", content::Reason::UnexpectedFile),
    ] {
        let mut versions = Versions::new(synthetic(), Origin::Start, 0, 8);
        let mut hidden = ChangeSet::new();
        hidden.remove(bad);
        versions.add_overlay(&hidden);
        let changes = versions.changes_from(&folder);
        assert_eq!(changes.get(bad), Some(None), "{bad}");
        let refused = versions.prepare(changes).unwrap_err();
        assert_eq!(refused.problems()[0].reason, reason, "{bad}");
    }
}

/// A prepared version commits only against the version it was prepared from, not another store's version of the same
/// number: staged (shown or committed), committed directly, or a rollback (council P3A r2).
#[test]
fn a_version_prepared_in_another_store_does_not_commit() {
    let mut mine = Versions::new(synthetic(), Origin::Start, 0, 8);
    let mut theirs = Versions::new(synthetic(), Origin::Start, 0, 8);
    // Their version 2 has other content than mine: the same number, another base.
    commit(&mut theirs, 9, 1);
    commit(&mut mine, 12, 1);
    let prepared = theirs.prepare(mage(theirs.current(), 11)).unwrap();
    assert_eq!(prepared.base(), Some(ContentVersion::new(2)));
    let plan = mine.stage(Arc::new(prepared), ChangeSet::new());
    assert!(mine.staged().is_none());
    assert!(matches!(mine.staged_plan(plan), Err(StageError::Stale { .. })));
    let prepared = theirs.prepare(mage(theirs.current(), 11)).unwrap();
    let plan = mine.stage(Arc::new(prepared), ChangeSet::new());
    assert!(matches!(
        mine.commit_staged(plan, Origin::Apply, 2),
        Err(StageError::Stale { .. })
    ));
    let prepared = theirs.prepare(mage(theirs.current(), 11)).unwrap();
    assert!(matches!(
        mine.commit(prepared, Origin::Apply, 2, ChangeSet::new()),
        Err(StageError::Stale { .. })
    ));
    let rollback = theirs.rollback(ContentVersion::new(1)).unwrap().prepare().unwrap();
    assert!(matches!(
        mine.commit(
            rollback,
            Origin::Rollback {
                to: ContentVersion::new(1)
            },
            2,
            ChangeSet::new()
        ),
        Err(StageError::Stale { .. })
    ));
    assert_eq!(base_speed(mine.current(), Class::Mage), 12);
    // Prepared against the same store's own version, it commits.
    let prepared = mine.prepare(mage(mine.current(), 11)).unwrap();
    mine.commit(prepared, Origin::Apply, 3, ChangeSet::new()).unwrap();
}
