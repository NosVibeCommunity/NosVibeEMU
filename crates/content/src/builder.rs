//! [`ContentBuilder`]: content written in code, for tests. It writes its documents as the files of a content folder
//! and prepares them as a folder is loaded, so it goes through the same checks, and the version it builds has a
//! source that change sets apply to.

use crate::grid::Grid;
use crate::kinds::format::FormatDoc;
use crate::kinds::map::MapDoc;
use crate::kinds::portal::PortalDoc;
use crate::kinds::world::WorldDoc;
use crate::prepare::prepare_as;
use crate::problem::{Location, Problem, Reason, Refused};
use crate::source::{ChangeSet, FORMAT_FILE, MAPS_FOLDER, PORTALS_FOLDER, WORLD_FILE, grid_path};
use crate::version::{Content, ContentVersion};
use ids::MapId;
use serde::Serialize;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The file the builder writes its maps to.
pub const BUILDER_MAPS: &str = "maps/builder.toml";
/// The file the builder writes its portals to.
pub const BUILDER_PORTALS: &str = "portals/builder.toml";

/// Builds a [`Content`] from documents and grids given in code.
///
/// The documents are written as the files of a content folder: `content.toml`, `world.toml`, every map in
/// [`BUILDER_MAPS`] and every portal in [`BUILDER_PORTALS`] (in the order given, one entry each), each grid in
/// `grids/<n>.bin`, and the other files given as they are ([`ContentBuilder::file`]). Problems name those files and
/// the line of each entry.
///
/// ```
/// use content::{ContentBuilder, Grid, MapDoc, MapFlag, WorldDoc};
/// # fn world() -> WorldDoc { content::testing::world_doc(1, (1, 1)) }
/// // The start and the safe place are on map 1, which must be a base map.
/// let town = MapDoc { flags: vec![MapFlag::Base], ..MapDoc::new(1, 1, 1) };
/// let content = ContentBuilder::new(world())
///     .grid(1, Grid::from_text("...\n...\n...").unwrap())
///     .map(town)
///     .build()
///     .unwrap();
/// assert_eq!(content.maps().len(), 1);
/// ```
#[derive(Debug)]
pub struct ContentBuilder {
    world: WorldDoc,
    grids: BTreeMap<MapId, Arc<[u8]>>,
    maps: Vec<MapDoc>,
    portals: Vec<PortalDoc>,
    files: BTreeMap<String, Arc<[u8]>>,
    version: ContentVersion,
}

/// A file of map documents, as written.
#[derive(Serialize)]
struct MapFile<'a> {
    map: &'a [MapDoc],
}

/// A file of portal documents, as written.
#[derive(Serialize)]
struct PortalFile<'a> {
    portal: &'a [PortalDoc],
}

impl ContentBuilder {
    /// Content with these world settings and nothing else yet, as [`ContentVersion::FIRST`].
    #[must_use]
    pub fn new(world: WorldDoc) -> Self {
        Self {
            world,
            grids: BTreeMap::new(),
            maps: Vec::new(),
            portals: Vec::new(),
            files: BTreeMap::new(),
            version: ContentVersion::FIRST,
        }
    }

    /// The version it builds.
    #[must_use]
    pub const fn version(mut self, version: ContentVersion) -> Self {
        self.version = version;
        self
    }

    /// The grid of a client map (replacing an earlier one).
    #[must_use]
    pub fn grid(mut self, client_map: u16, grid: Grid) -> Self {
        self.grids.insert(MapId::new(client_map), grid.file().into());
        self
    }

    /// A map.
    #[must_use]
    pub fn map(mut self, map: MapDoc) -> Self {
        self.maps.push(map);
        self
    }

    /// A portal.
    #[must_use]
    pub fn portal(mut self, portal: PortalDoc) -> Self {
        self.portals.push(portal);
        self
    }

    /// Another file of the folder, as written (the game data's files: `items/00.toml`, `texts/uk/item.txt`, ...);
    /// replaces an earlier one of the same path.
    #[must_use]
    pub fn file(mut self, path: &str, bytes: impl Into<Arc<[u8]>>) -> Self {
        self.files.insert(path.to_owned(), bytes.into());
        self
    }

    /// The files of a content folder holding these documents and grids.
    ///
    /// # Errors
    ///
    /// [`Refused`] when a document cannot be written as TOML (no document of this crate does that).
    pub fn files(&self) -> Result<ChangeSet, Refused> {
        let mut files = ChangeSet::new();
        files.write(FORMAT_FILE, toml_bytes(FORMAT_FILE, &FormatDoc::current())?);
        files.write(WORLD_FILE, toml_bytes(WORLD_FILE, &self.world)?);
        if !self.maps.is_empty() {
            files.write(BUILDER_MAPS, toml_bytes(MAPS_FOLDER, &MapFile { map: &self.maps })?);
        }
        if !self.portals.is_empty() {
            let portals = PortalFile { portal: &self.portals };
            files.write(BUILDER_PORTALS, toml_bytes(PORTALS_FOLDER, &portals)?);
        }
        for (client_map, grid) in &self.grids {
            files.write(grid_path(*client_map), Arc::clone(grid));
        }
        for (path, bytes) in &self.files {
            files.write(path.as_str(), Arc::clone(bytes));
        }
        Ok(files)
    }

    /// The checked content.
    ///
    /// # Errors
    ///
    /// [`Refused`] with every problem, as loading a folder of [`ContentBuilder::files`] would list them.
    pub fn build(self) -> Result<Content, Refused> {
        let files = self.files()?;
        Ok(prepare_as(None, files, self.version)?.into_content())
    }
}

/// A document written as TOML.
fn toml_bytes(file: &str, doc: &impl Serialize) -> Result<Vec<u8>, Refused> {
    toml::to_string(doc).map(String::into_bytes).map_err(|error| {
        let problem = Problem::new(Location::file(file), Reason::Syntax(error.to_string()));
        Refused::new(vec![problem])
    })
}
