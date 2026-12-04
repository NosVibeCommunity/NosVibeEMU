//! The synthetic content set (`synthetic-content/`), which every test and scenario of the server uses: it loads, and
//! its grids are its drawings.

use crate::support::grid;
use content::{CellPos, Destination, GRIDS_FOLDER, Grid};
use ids::{MapId, PortalId};
use std::collections::BTreeSet;
use std::fs;
use std::path::{Path, PathBuf};

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content")
}

/// The numbers of the files of a folder with an extension.
fn numbers(folder: &Path, extension: &str) -> BTreeSet<u16> {
    fs::read_dir(folder)
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .filter(|path| path.extension().is_some_and(|e| e == extension))
        .map(|path| path.file_stem().unwrap().to_str().unwrap().parse().unwrap())
        .collect()
}

#[test]
fn every_grid_is_its_drawing() {
    let root = root();
    let drawings = numbers(&root.join("drawings"), "txt");
    assert_eq!(drawings, numbers(&root.join(GRIDS_FOLDER), "bin"));
    for number in drawings {
        let drawn = Grid::from_text(&fs::read_to_string(root.join(format!("drawings/{number}.txt"))).unwrap()).unwrap();
        let stored = fs::read(root.join(format!("{GRIDS_FOLDER}/{number}.bin"))).unwrap();
        assert_eq!(
            drawn.to_bytes(),
            stored,
            "grids/{number}.bin is not drawings/{number}.txt: run `importer grid-from-text` (synthetic-content/README.md)"
        );
    }
}

#[test]
fn the_synthetic_content_loads() {
    let content = content::load(&root()).unwrap_or_else(|refused| panic!("{refused}"));
    assert_eq!(content.maps().len(), 5);
    assert!(content.maps().iter().all(|map| map.flags().is_base()));
    assert_eq!(content.portals().len(), 7);
    // The field's portal to the safe room leads to a random cell; every other portal to a fixed one.
    let random = content
        .portals()
        .iter()
        .filter(|portal| matches!(portal.destination(), Destination::Random { .. }));
    assert_eq!(random.map(|portal| portal.id()).collect::<Vec<_>>(), [PortalId::new(4)]);
    // The corridor's pillar, which walk tests aim at.
    let corridor = grid(&content, 3);
    assert!(!corridor.is_walkable(CellPos::new(20, 2)));
    assert!(corridor.is_walkable(CellPos::new(19, 2)) && corridor.is_walkable(CellPos::new(20, 1)));
    let world = content.world();
    assert_eq!((world.start().map, world.safe().map), (MapId::new(1), MapId::new(4)));
    // The town and its twin are linked both ways, the twin drawn on the town's grid.
    let (town, twin) = (content.map(MapId::new(1)).unwrap(), content.map(MapId::new(5)).unwrap());
    assert_eq!(
        (town.linked(), twin.linked()),
        (Some(MapId::new(5)), Some(MapId::new(1)))
    );
    assert!(std::ptr::eq(
        grid(&content, twin.id().get()),
        grid(&content, town.id().get())
    ));
}

/// The digest names the content: the same files give the same digest, and an edit that keeps every size (one cell, one
/// world setting) gives another.
#[test]
fn the_digest_changes_with_any_definition_or_cell() {
    use content::{ContentBuilder, MapDoc, MapFlag};
    let build = |grid: &str, safe: (u16, u16)| {
        ContentBuilder::new(content::testing::world_doc(1, safe))
            .grid(1, Grid::from_text(grid).unwrap())
            .map(MapDoc {
                flags: vec![MapFlag::Base],
                ..MapDoc::new(1, 1001, 1)
            })
            .build()
            .unwrap()
    };
    let base = build("....\n....", (1, 1));
    assert_eq!(base.digest(), build("....\n....", (1, 1)).digest());
    let cell = build("....\n..#.", (1, 1));
    assert_eq!(cell.grid_bytes(), base.grid_bytes());
    assert_ne!(cell.digest(), base.digest());
    assert_ne!(build("....\n....", (2, 1)).digest(), base.digest());
    let loaded = content::load(&root()).unwrap();
    assert_eq!(loaded.digest(), content::load(&root()).unwrap().digest());

    // Maps that share a client map's grid (hashed once): a cell of the shared grid, or which grid a map uses, still
    // changes the digest (council K15).
    let shared = |grid: &str, second_client_map: u16| {
        ContentBuilder::new(content::testing::world_doc(1, (1, 1)))
            .grid(1, Grid::from_text(grid).unwrap())
            .grid(2, Grid::from_text("....\n....").unwrap())
            .map(MapDoc {
                flags: vec![MapFlag::Base],
                ..MapDoc::new(1, 1001, 1)
            })
            .map(MapDoc {
                client_map: Some(second_client_map),
                ..MapDoc::new(2, 1002, 1)
            })
            .build()
            .unwrap()
    };
    let one = shared("....\n....", 1);
    assert_eq!(one.digest(), shared("....\n....", 1).digest());
    assert_ne!(one.digest(), shared("....\n...#", 1).digest());
    assert_ne!(
        one.digest(),
        shared("....\n....", 2).digest(),
        "the same cells under another client map"
    );
}
