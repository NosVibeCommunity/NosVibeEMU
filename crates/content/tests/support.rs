//! Scratch content directories and small builders shared by the tests.

use content::{ContentBuilder, Grid, MapDoc, MapFlag, PortalDoc, Problem, Reason, Refused};
use std::fs;
use std::path::{Path, PathBuf};

/// A content directory of its own under the system's temporary folder, removed when dropped.
pub struct Scratch {
    root: PathBuf,
}

impl Scratch {
    /// An empty directory, named after the test.
    pub fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("nosvibe-content-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    /// The directory.
    pub fn root(&self) -> &Path {
        &self.root
    }

    /// Writes a file under the directory, making its folders.
    pub fn write(&self, file: &str, bytes: impl AsRef<[u8]>) -> &Self {
        let path = self.root.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
        self
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// A 6 by 4 room: walls around, one pillar at (3, 2).
pub const ROOM: &str = "\
######
#....#
#..#.#
######
";

/// Content with the world on map 1 at (1, 1) and maps 1 and 2, both rooms; map 1 is a base map, map 2 is not.
pub fn two_rooms() -> ContentBuilder {
    ContentBuilder::new(content::testing::world_doc(1, (1, 1)))
        .grid(1, Grid::from_text(ROOM).unwrap())
        .grid(2, Grid::from_text(ROOM).unwrap())
        .map(base_map(1, 101, 1))
        .map(MapDoc::new(2, 102, 2))
}

/// A map with the `base` flag, as the start and the safe place need.
pub fn base_map(id: u16, name_id: u32, music: u32) -> MapDoc {
    MapDoc {
        flags: vec![MapFlag::Base],
        ..MapDoc::new(id, name_id, music)
    }
}

/// A portal from a cell of one map to a cell of another (or a random one).
pub fn portal(id: u32, from: (u16, u16, u16), to_map: u16, to: Option<(u16, u16)>) -> PortalDoc {
    let (map, x, y) = from;
    PortalDoc {
        id,
        map,
        x,
        y,
        to_map,
        to_x: to.map(|(x, _)| x),
        to_y: to.map(|(_, y)| y),
        kind: -1,
        disabled: false,
    }
}

/// The problems of refused content, as (file, line, field, reason).
pub fn problems(refused: &Refused) -> Vec<(String, Option<usize>, Option<&'static str>, Reason)> {
    refused
        .problems()
        .iter()
        .map(|Problem { location, reason }| {
            (
                location.file.display().to_string(),
                location.line,
                location.field,
                reason.clone(),
            )
        })
        .collect()
}

/// The reasons of refused content, in order.
pub fn reasons(refused: &Refused) -> Vec<Reason> {
    refused
        .problems()
        .iter()
        .map(|problem| problem.reason.clone())
        .collect()
}

/// The synthetic content folder (`synthetic-content/`).
pub fn synthetic_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content")
}

/// Grid 6 of the synthetic content, which no map uses (so loading never reads it): a change set that draws a map on
/// it carries its file.
pub fn spare_grid() -> Vec<u8> {
    fs::read(synthetic_root().join("grids/6.bin")).unwrap()
}

/// The synthetic content, loaded.
pub fn synthetic() -> content::Content {
    content::load(&synthetic_root()).unwrap_or_else(|refused| panic!("{refused}"))
}

content::declare_reads!(
    /// The tests read every part, as a host does (`docs/spec/content/reload.md` §3: outside the crate, the grid, the
    /// client map and the base speeds are reached through a view).
    pub struct Everything {
        MapGrid: ReadAtUse,
        MapAttributes: ReadAtUse,
        Portals: ReadAtUse,
        WorldSettings: ReadAtUse,
        BaseSpeed: ReadAtUse,
    }
);

/// A map's grid.
pub fn grid(content: &content::Content, map: u16) -> &Grid {
    content.view::<Everything>().grid(ids::MapId::new(map)).unwrap()
}

/// The client map a map is drawn as.
pub fn client_map(content: &content::Content, map: u16) -> ids::MapId {
    content.view::<Everything>().client_map(ids::MapId::new(map)).unwrap()
}

/// A class's base speed.
pub fn base_speed(content: &content::Content, class: ids::Class) -> u8 {
    content.view::<Everything>().base_speed(class)
}
