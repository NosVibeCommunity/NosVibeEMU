//! The synthetic content set (`synthetic-content/`), which every test and scenario of the server uses: it loads, and
//! its grids are its drawings.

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
    assert_eq!(content.maps().len(), 4);
    assert!(content.maps().iter().all(|map| map.flags().is_base()));
    assert_eq!(content.portals().len(), 6);
    // The field's portal to the safe room leads to a random cell; every other portal to a fixed one.
    let random = content
        .portals()
        .iter()
        .filter(|portal| matches!(portal.destination(), Destination::Random { .. }));
    assert_eq!(random.map(|portal| portal.id()).collect::<Vec<_>>(), [PortalId::new(4)]);
    // The corridor's pillar, which walk tests aim at.
    let corridor = content.map(MapId::new(3)).unwrap().grid();
    assert!(!corridor.is_walkable(CellPos::new(20, 2)));
    assert!(corridor.is_walkable(CellPos::new(19, 2)) && corridor.is_walkable(CellPos::new(20, 1)));
    let world = content.world();
    assert_eq!((world.start().map, world.safe().map), (MapId::new(1), MapId::new(4)));
}
