//! A change set applied to a version (`docs/spec/content/reload.md` §1–2): only changed files are read, equal tables
//! are shared, the diff names every part that changed and the maps it touches.

use crate::support::{client_map, grid, spare_grid, synthetic};
use content::reload::{ContentKind, ContentPart};
use content::{ChangeSet, Content, ContentVersion, Diff, Grid, Reason, Touched};
use ids::{Class, MapId, PortalId};
use std::sync::Arc;

/// A file of the version's source, as text.
fn text(content: &Content, path: &str) -> String {
    String::from_utf8(content.source().file(path).unwrap().to_vec()).unwrap()
}

/// The version after one file is replaced by its text with `from` replaced by `to` (once, and it must be there).
fn edit(content: &Content, path: &str, from: &str, to: &str) -> content::Prepared {
    let old = text(content, path);
    assert_eq!(old.matches(from).count(), 1, "{from:?} once in {path}");
    let mut changes = ChangeSet::new();
    changes.write(path, old.replace(from, to).into_bytes());
    content::prepare(content, changes).unwrap_or_else(|refused| panic!("{refused}"))
}

fn maps(ids: &[u16]) -> Vec<MapId> {
    ids.iter().copied().map(MapId::new).collect()
}

#[test]
fn a_changed_portal_changes_the_portals_alone_and_shares_every_other_table() {
    let base = synthetic();
    let prepared = edit(&base, "portals/portals.toml", "x = 22\ny = 6", "x = 21\ny = 6");
    let (next, diff) = (prepared.content(), prepared.diff());
    assert_eq!(next.version(), ContentVersion::new(2));
    assert_eq!(prepared.base(), Some(ContentVersion::FIRST));
    assert_eq!(diff.parts().collect::<Vec<_>>(), [ContentPart::Portals]);
    assert_eq!(diff.portals().changed(), [PortalId::new(1)]);
    assert_eq!(diff.maps(ContentPart::Portals), Touched::Maps(&maps(&[1])));
    assert_eq!(diff.maps(ContentPart::MapGrid), Touched::None);
    assert!(next.shares_table_with(&base, ContentKind::Map));
    assert!(next.shares_table_with(&base, ContentKind::World));
    assert!(!next.shares_table_with(&base, ContentKind::Portal));
    // The index follows the new table.
    let cells: Vec<_> = next.portals_on(MapId::new(1)).map(|p| (p.id(), p.cell().x)).collect();
    assert_eq!(cells, [(PortalId::new(1), 21), (PortalId::new(2), 1)]);
    // Only the changed file is in the change set; every other file's bytes are the same allocation.
    assert_eq!(prepared.changes().len(), 1);
    for (path, bytes) in base
        .source()
        .files()
        .filter(|(path, _)| *path != "portals/portals.toml")
    {
        assert!(Arc::ptr_eq(bytes, next.source().file(path).unwrap()), "{path}");
    }
    assert_ne!(next.digest(), base.digest());
    assert_eq!(*diff, Diff::between(&base, next));
}

/// A portal moved to another map touches both maps.
#[test]
fn a_portal_moved_to_another_map_touches_the_map_before_and_after() {
    let base = synthetic();
    let prepared = edit(
        &base,
        "portals/portals.toml",
        "map = 1\nx = 22\ny = 6",
        "map = 4\nx = 2\ny = 2",
    );
    assert_eq!(
        prepared.diff().maps(ContentPart::Portals),
        Touched::Maps(&maps(&[1, 4]))
    );
}

#[test]
fn the_same_bytes_change_nothing_and_share_everything() {
    let base = synthetic();
    let mut changes = ChangeSet::new();
    for (path, bytes) in base.source().files() {
        changes.write(path, bytes.to_vec());
    }
    let prepared = content::prepare(&base, changes).unwrap();
    assert!(prepared.diff().is_empty());
    assert!(prepared.changes().is_empty());
    assert_eq!(prepared.diff().to_string(), "no change");
    let next = prepared.content();
    for kind in [ContentKind::Map, ContentKind::Portal, ContentKind::World] {
        assert!(next.shares_table_with(&base, kind), "{kind:?}");
    }
    assert_eq!(next.digest(), base.digest());
    // Only the map of files is its own (each file is shared).
    assert!(next.unshared_bytes(&base) < base.source().len() * 64);
}

/// A shared copy of a version (council P3B r2, W6) is another object with the same number, digest, files and tables:
/// dropping the original leaves the copy whole.
#[test]
fn a_shared_copy_holds_the_same_tables_and_lives_on_its_own() {
    let base = Arc::new(synthetic());
    let copy = base.share();
    let weak = Arc::downgrade(&base);
    for kind in [ContentKind::Map, ContentKind::Portal, ContentKind::World] {
        assert!(copy.shares_table_with(&base, kind), "{kind:?}");
    }
    assert_eq!((copy.version(), copy.digest()), (base.version(), base.digest()));
    assert!(copy.unshared_bytes(&base) < base.source().len() * 64);
    drop(base);
    assert_eq!(weak.strong_count(), 0, "the copy holds no reference to the original");
    assert_eq!(copy.maps().len(), synthetic().maps().len());
}

/// D36: a grid's cells are the grid part of every map drawn on it; the attributes stay unchanged.
#[test]
fn a_changed_grid_changes_the_grid_of_every_map_drawn_on_it() {
    let base = synthetic();
    let mut bytes = base.source().file("grids/1.bin").unwrap().to_vec();
    let cell = Grid::HEADER_LEN + 2 * 24 + 2;
    bytes[cell] ^= 1;
    let mut changes = ChangeSet::new();
    changes.write("grids/1.bin", bytes);
    let prepared = content::prepare(&base, changes).unwrap();
    let diff = prepared.diff();
    assert_eq!(diff.parts().collect::<Vec<_>>(), [ContentPart::MapGrid]);
    // The town and its twin are drawn on grid 1.
    assert_eq!(diff.map_grid().changed(), maps(&[1, 5]));
    assert_eq!(diff.maps(ContentPart::MapGrid), Touched::Maps(&maps(&[1, 5])));
    let next = prepared.content();
    assert!(!next.shares_table_with(&base, ContentKind::Map));
    assert!(next.shares_table_with(&base, ContentKind::Portal));
    // Maps of one client map still share one grid, which holds the source file's bytes.
    let (town, twin) = (grid(next, 1), grid(next, 5));
    assert!(std::ptr::eq(town, twin));
    assert_eq!(
        town.file().as_ptr(),
        next.source().file("grids/1.bin").unwrap().as_ptr()
    );
    // The other grids are the base's.
    assert!(grid(next, 2).shares_file_with(grid(&base, 2)));
}

/// D36: a map drawn as another client map changes its grid part (the grid and the drawing), not its attributes.
#[test]
fn a_changed_client_map_is_a_grid_change() {
    let base = synthetic();
    let mut changes = ChangeSet::new();
    changes
        .write(
            "maps/maps.toml",
            text(&base, "maps/maps.toml")
                .replace("id = 2\n", "id = 2\nclient_map = 6\n")
                .into_bytes(),
        )
        .write("grids/6.bin", spare_grid());
    let prepared = content::prepare(&base, changes).unwrap();
    let diff = prepared.diff();
    assert_eq!(diff.parts().collect::<Vec<_>>(), [ContentPart::MapGrid]);
    assert_eq!(diff.map_grid().changed(), maps(&[2]));
    assert_eq!(client_map(prepared.content(), 2), MapId::new(6));
}

#[test]
fn a_changed_name_music_flag_or_link_is_an_attribute_change() {
    let base = synthetic();
    let music = edit(&base, "maps/maps.toml", "music = 3\n", "music = 33\n");
    assert_eq!(music.diff().parts().collect::<Vec<_>>(), [ContentPart::MapAttributes]);
    assert_eq!(
        music.diff().maps(ContentPart::MapAttributes),
        Touched::Maps(&maps(&[3]))
    );
    assert_eq!(music.diff().to_string(), "map attributes: changed 3");
    let name = edit(&base, "maps/maps.toml", "name_id = 1004\n", "name_id = 7\n");
    assert_eq!(name.diff().map_attributes().changed(), maps(&[4]));
}

#[test]
fn world_settings_and_base_speeds_are_two_parts() {
    let base = synthetic();
    let speed = edit(&base, "world.toml", "mage = 13", "mage = 12");
    assert_eq!(speed.diff().parts().collect::<Vec<_>>(), [ContentPart::BaseSpeed]);
    assert_eq!(speed.diff().base_speed(), [Class::Mage]);
    assert_eq!(speed.diff().maps(ContentPart::BaseSpeed), Touched::All);
    assert_eq!(speed.diff().to_string(), "base speed: Mage");
    let cooldown = edit(&base, "world.toml", "cooldown_ms = 2000", "cooldown_ms = 2500");
    assert_eq!(
        cooldown.diff().parts().collect::<Vec<_>>(),
        [ContentPart::WorldSettings]
    );
    assert!(cooldown.diff().base_speed().is_empty());
}

/// A map added and one removed (with its portals): grid changes, touched; the portals removed with it.
#[test]
fn added_and_removed_maps_are_grid_changes() {
    let base = synthetic();
    let mut changes = ChangeSet::new();
    let added = text(&base, "maps/maps.toml") + "\n[[map]]\nid = 9\nclient_map = 6\nname_id = 9\nmusic = 9\n";
    changes.write("maps/maps.toml", added.into_bytes());
    // Grid 6 is not in the version (no map used it): the change carries it.
    assert!(base.source().file("grids/6.bin").is_none());
    let missing = content::prepare(&base, changes.clone()).unwrap_err();
    assert!(
        missing
            .problems()
            .iter()
            .any(|p| matches!(p.reason, Reason::MissingGrid(_))),
        "{missing}"
    );
    changes.write("grids/6.bin", spare_grid());
    let prepared = content::prepare(&base, changes).unwrap();
    assert_eq!(prepared.diff().map_grid().added(), maps(&[9]));
    assert_eq!(prepared.diff().parts().collect::<Vec<_>>(), [ContentPart::MapGrid]);
    assert_eq!(grid(prepared.content(), 9).width(), 32);

    let removed = content::probe::remove_map(&base, MapId::new(3)).unwrap();
    let prepared = content::prepare(&base, removed).unwrap();
    let diff = prepared.diff();
    assert_eq!(diff.map_grid().removed(), maps(&[3]));
    // The corridor's two portals and the town's portal to it.
    assert_eq!(
        diff.portals().removed(),
        [PortalId::new(2), PortalId::new(5), PortalId::new(7)]
    );
    assert_eq!(diff.maps(ContentPart::Portals), Touched::Maps(&maps(&[1, 3])));
    assert_eq!(
        diff.to_string(),
        "map grid: added none; removed 3; changed none\nportals: added none; removed 2, 5, 7; changed none; on maps 1, 3"
    );
}

/// A refused change set names the changed file's problems; nothing of it is kept.
#[test]
fn a_refused_change_set_lists_its_problems() {
    let base = synthetic();
    let mut changes = ChangeSet::new();
    let portals = text(&base, "portals/portals.toml").replace("to_x = 3\nto_y = 10", "to_x = 0\nto_y = 0");
    changes
        .write("portals/portals.toml", portals.into_bytes())
        .write("maps/new.toml", b"[[map]]\nid = \"x\"\n".to_vec())
        .remove("grids/4.bin");
    let refused = content::prepare(&base, changes).unwrap_err();
    let found: Vec<_> = refused
        .problems()
        .iter()
        .map(|p| (p.location.file.display().to_string(), p.reason.clone()))
        .collect();
    assert!(
        matches!(&found[0], (file, Reason::Syntax(_)) if file == "maps/new.toml"),
        "{refused}"
    );
    assert_eq!(
        found[1],
        ("maps/maps.toml".to_owned(), Reason::MissingGrid(MapId::new(4)))
    );
    assert!(
        matches!(&found[2], (file, Reason::NotWalkable { .. }) if file == "portals/portals.toml"),
        "{refused}"
    );
}

/// Paths outside the content (a README, a hidden file) are ignored; a path out of the folder is refused.
#[test]
fn paths_that_are_not_content_are_ignored_and_bad_paths_refused() {
    let base = synthetic();
    let mut changes = ChangeSet::new();
    changes
        .write("README.md", b"notes".to_vec())
        .write("maps/.swap", b"x".to_vec())
        .write("drawings/1.txt", b"#".to_vec())
        .remove("maps/missing.toml");
    let prepared = content::prepare(&base, changes).unwrap();
    assert!(prepared.changes().is_empty());
    assert!(prepared.content().source().file("README.md").is_none());
    for bad in [
        "../world.toml",
        "/world.toml",
        "maps//a.toml",
        "maps\\a.toml",
        "maps/./a.toml",
        "",
    ] {
        // A write or a removal: every path of a change set is checked.
        for write in [true, false] {
            let mut changes = ChangeSet::new();
            if write {
                changes.write(bad, b"x".to_vec());
            } else {
                changes.remove(bad);
            }
            let refused = content::prepare(&base, changes).unwrap_err();
            assert_eq!(
                refused.problems().iter().map(|p| p.reason.clone()).collect::<Vec<_>>(),
                [Reason::BadPath],
                "{bad:?}, write {write}"
            );
        }
    }
    for write in [true, false] {
        let mut changes = ChangeSet::new();
        if write {
            changes.write("maps/sub/a.toml", b"".to_vec());
        } else {
            changes.remove("maps/sub/a.toml");
        }
        let refused = content::prepare(&base, changes).unwrap_err();
        assert_eq!(refused.problems()[0].reason, Reason::UnexpectedFile, "write {write}");
    }
}

/// The digest is the content's, not the path taken to it: a change and its undoing give the first digest back; the
/// same definitions written in other files give the same digest.
#[test]
fn the_digest_names_the_definitions_whatever_the_path_to_them() {
    let base = synthetic();
    let there = edit(&base, "world.toml", "mage = 13", "mage = 12");
    let back = edit(there.content(), "world.toml", "mage = 12", "mage = 13");
    assert_eq!(back.content().digest(), base.digest());
    assert_eq!(back.content().version(), ContentVersion::new(3));
    // The maps in two files: other bytes, the same definitions.
    let maps = text(&base, "maps/maps.toml");
    let (first, second) = maps.split_at(maps.find("# An open field").unwrap());
    let mut changes = ChangeSet::new();
    changes.write("maps/maps.toml", first.as_bytes().to_vec());
    changes.write("maps/more.toml", second.as_bytes().to_vec());
    let split = content::prepare(&base, changes).unwrap();
    assert!(split.diff().is_empty());
    assert_eq!(split.content().digest(), base.digest());
}

#[test]
fn change_sets_compare_sources_and_folders() {
    let base = synthetic();
    let next = edit(&base, "world.toml", "mage = 13", "mage = 12");
    let back = ChangeSet::between(next.content().source(), base.source());
    assert_eq!(back.iter().map(|(path, _)| path).collect::<Vec<_>>(), ["world.toml"]);
    assert!(Arc::ptr_eq(
        back.get("world.toml").unwrap().unwrap(),
        base.source().file("world.toml").unwrap()
    ));

    // A folder's whole content against a version: what differs, and the files that are gone.
    let mut folder = content::read_folder(&crate::support::synthetic_root()).unwrap();
    assert!(folder.get("grids/6.bin").is_none(), "a grid no map uses is not read");
    folder.remove("portals/portals.toml");
    folder.write("maps/extra.toml", b"".to_vec());
    let relative = folder.relative_to(next.content().source());
    let paths: Vec<_> = relative.iter().map(|(path, bytes)| (path, bytes.is_some())).collect();
    assert_eq!(
        paths,
        [
            ("maps/extra.toml", true),
            ("portals/portals.toml", false),
            ("world.toml", true)
        ]
    );

    // A layer replaces the changes of its paths.
    let mut layered = ChangeSet::new();
    layered.write("a", b"1".to_vec()).write("b", b"1".to_vec());
    let mut over = ChangeSet::new();
    over.remove("a").write("c", b"2".to_vec());
    layered.layer(&over);
    let got: Vec<_> = layered.iter().map(|(p, b)| (p, b.map(|b| b.to_vec()))).collect();
    assert_eq!(
        got,
        [("a", None), ("b", Some(b"1".to_vec())), ("c", Some(b"2".to_vec()))]
    );
    assert_eq!(layered.bytes(), 2);
}

/// D53: a version after a one-portal change holds little beyond what it shares with the one before: the portal file,
/// the portal table and index, and the map of its files.
#[test]
fn a_version_after_a_small_change_shares_nearly_everything() {
    let base = synthetic();
    let next = edit(&base, "portals/portals.toml", "x = 22\ny = 6", "x = 21\ny = 6");
    let (next, heap) = (next.content(), base.heap_bytes());
    let unshared = next.unshared_bytes(&base);
    let portal_file = base.source().file("portals/portals.toml").unwrap().len();
    assert!(unshared > portal_file, "{unshared}");
    // The map of its files is its own: 32 bytes a file (a path's `Arc` and the file's).
    let files = base.source().len() * 32;
    assert!(unshared < portal_file + files + 1536, "{unshared} of {heap}");
    assert!(heap > base.grid_bytes());
}

/// The data kinds whose tables a version shares with `other` (every one of them, when the data was reused).
fn shares_all_data(next: &Content, base: &Content) -> bool {
    [
        ContentKind::Item,
        ContentKind::Card,
        ContentKind::Skill,
        ContentKind::Monster,
        ContentKind::ShellOption,
        ContentKind::Rune,
        ContentKind::CellonOption,
        ContentKind::Tattoo,
        ContentKind::ClassStats,
        ContentKind::Formula,
        ContentKind::Text,
        ContentKind::Spawn,
        ContentKind::Drop,
        ContentKind::Progression,
    ]
    .into_iter()
    .all(|kind| next.shares_table_with(base, kind))
}

/// A change to portals, maps or grids alone reuses the base's game data as it is: not rebuilt, its reference checks
/// not run again; every data table and the gaps are the base's own allocations.
#[test]
fn a_portal_map_or_grid_change_reuses_the_data() {
    let base = synthetic();
    let portal = edit(&base, "portals/portals.toml", "x = 22\ny = 6", "x = 21\ny = 6");
    let map = edit(&base, "maps/maps.toml", "music = 3\n", "music = 33\n");
    let mut bytes = base.source().file("grids/1.bin").unwrap().to_vec();
    bytes[Grid::HEADER_LEN + 2 * 24 + 2] ^= 1;
    let mut changes = ChangeSet::new();
    changes.write("grids/1.bin", bytes);
    let grid = content::prepare(&base, changes).unwrap();
    for (name, prepared) in [("portal", &portal), ("map", &map), ("grid", &grid)] {
        let next = prepared.content();
        assert!(prepared.data_reused(), "{name}: the data was rebuilt");
        assert!(std::ptr::eq(next.gaps(), base.gaps()), "{name}");
        assert!(shares_all_data(next, &base), "{name}");
    }
}

/// Any write or removal of a data file rebuilds the data and runs the reference checks again, even beside a portal
/// change and even when the data comes out equal.
#[test]
fn a_data_write_or_removal_rebuilds_the_data_and_checks_its_references() {
    let base = synthetic();
    // Equal items in other words: the data is rebuilt and checked, then its tables are shared again (equality
    // decides).
    let mut changes = ChangeSet::new();
    changes
        .write(
            "portals/portals.toml",
            text(&base, "portals/portals.toml")
                .replace("x = 22\ny = 6", "x = 21\ny = 6")
                .into_bytes(),
        )
        .write(
            "items/01.toml",
            text(&base, "items/01.toml")
                .replacen("price = 25\n", "price = 25 # the same\n", 1)
                .into_bytes(),
        );
    let reworded = content::prepare(&base, changes).unwrap();
    assert!(!reworded.data_reused());
    assert!(shares_all_data(reworded.content(), &base));
    // A dangling reference written beside a portal change is refused.
    let mut changes = ChangeSet::new();
    changes
        .write(
            "portals/portals.toml",
            text(&base, "portals/portals.toml")
                .replace("x = 22\ny = 6", "x = 21\ny = 6")
                .into_bytes(),
        )
        .write(
            "items/00.toml",
            text(&base, "items/00.toml")
                .replacen("second = 1, cast = 1", "second = 9, cast = 1", 1)
                .into_bytes(),
        );
    let refused = content::prepare(&base, changes).expect_err("a dangling card is refused");
    assert!(
        refused.problems().iter().any(|problem| problem.reason
            == Reason::Unknown {
                kind: ContentKind::Card,
                id: 9
            }),
        "{refused}"
    );
    // A removal of a data file is a data change too: removing the cards the items name is refused.
    let mut changes = ChangeSet::new();
    changes.remove("cards/00.toml");
    let refused = content::prepare(&base, changes).expect_err("removing named cards is refused");
    assert!(
        refused.problems().iter().any(|problem| problem.reason
            == Reason::Unknown {
                kind: ContentKind::Card,
                id: 1
            }),
        "{refused}"
    );
}
