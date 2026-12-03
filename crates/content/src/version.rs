//! [`Content`]: one immutable version of all game content.

use crate::kinds::map::MapDef;
use crate::kinds::portal::Portals;
use crate::kinds::world::WorldSettings;
use crate::table::Table;
use core::fmt;
use ids::MapId;
use std::collections::BTreeMap;
use std::sync::Arc;

/// The number of a content version: 1 for the content a server starts with, one more for each committed change
/// (Phase 3).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ContentVersion(u64);

impl ContentVersion {
    /// The content a server starts with.
    pub const FIRST: Self = Self(1);

    /// The version of a number.
    #[must_use]
    pub const fn new(number: u64) -> Self {
        Self(number)
    }

    /// Its number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for ContentVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// One version of the content: a table per kind, each in an `Arc` so that a later version which leaves a kind
/// unchanged shares its table. Everything in it is checked ([`crate::Problem`] lists what is refused), immutable and
/// not `Clone`: code reads definitions by borrowing them for one step and keeps only their IDs.
#[derive(Debug)]
pub struct Content {
    version: ContentVersion,
    maps: Arc<Table<MapDef>>,
    portals: Arc<Portals>,
    world: Arc<WorldSettings>,
}

impl Content {
    pub(crate) fn new(
        version: ContentVersion,
        maps: Arc<Table<MapDef>>,
        portals: Arc<Portals>,
        world: Arc<WorldSettings>,
    ) -> Self {
        Self {
            version,
            maps,
            portals,
            world,
        }
    }

    /// Its version.
    #[must_use]
    pub const fn version(&self) -> ContentVersion {
        self.version
    }

    /// Every map.
    #[must_use]
    pub fn maps(&self) -> &Table<MapDef> {
        &self.maps
    }

    /// A map.
    #[must_use]
    pub fn map(&self, id: MapId) -> Option<&MapDef> {
        self.maps.get(id)
    }

    /// Every portal.
    #[must_use]
    pub fn portals(&self) -> &Portals {
        &self.portals
    }

    /// The world settings.
    #[must_use]
    pub fn world(&self) -> &WorldSettings {
        &self.world
    }

    /// The bytes of grid cells this version holds, each client map's grid counted once (maps of one client map share
    /// it): what maps cost before any of them runs (plan §11, "cold map").
    #[must_use]
    pub fn grid_bytes(&self) -> usize {
        let grids: BTreeMap<MapId, usize> = self
            .maps
            .iter()
            .map(|map| (map.client_map(), map.grid().heap_bytes()))
            .collect();
        grids.values().sum()
    }
}
