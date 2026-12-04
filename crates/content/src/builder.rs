//! [`ContentBuilder`]: content written in code, for tests. It goes through the same checks as a directory.

use crate::assemble::{GridSlot, Located, Sources, WorldSlot, assemble};
use crate::grid::Grid;
use crate::kinds::map::MapDoc;
use crate::kinds::portal::PortalDoc;
use crate::kinds::world::WorldDoc;
use crate::problem::{Location, Refused};
use crate::version::{Content, ContentVersion};
use ids::MapId;
use std::sync::Arc;

/// Builds a [`Content`] from documents and grids given in code.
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
    sources: Sources,
    version: ContentVersion,
}

impl ContentBuilder {
    /// Content with these world settings and nothing else yet, as [`ContentVersion::FIRST`].
    #[must_use]
    pub fn new(world: WorldDoc) -> Self {
        let sources = Sources {
            world: WorldSlot::Ready(Self::located(world)),
            ..Sources::default()
        };
        Self {
            sources,
            version: ContentVersion::FIRST,
        }
    }

    /// The version it builds.
    #[must_use]
    pub fn version(mut self, version: ContentVersion) -> Self {
        self.version = version;
        self
    }

    /// The grid of a client map (replacing an earlier one).
    #[must_use]
    pub fn grid(mut self, client_map: u16, grid: Grid) -> Self {
        self.sources
            .grids
            .insert(MapId::new(client_map), GridSlot::Ready(Arc::new(grid)));
        self
    }

    /// A map.
    #[must_use]
    pub fn map(mut self, map: MapDoc) -> Self {
        self.sources.maps.push(Self::located(map));
        self
    }

    /// A portal.
    #[must_use]
    pub fn portal(mut self, portal: PortalDoc) -> Self {
        self.sources.portals.push(Self::located(portal));
        self
    }

    /// The checked content.
    ///
    /// # Errors
    ///
    /// [`Refused`] with every problem, as loading a directory would list them (their file is
    /// [`Location::BUILDER`]).
    pub fn build(self) -> Result<Content, Refused> {
        assemble(self.sources, self.version)
    }

    fn located<T>(doc: T) -> Located<T> {
        Located {
            location: Location::file(Location::BUILDER),
            doc,
        }
    }
}
