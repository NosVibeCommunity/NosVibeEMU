//! [`Content`]: one immutable version of all game content (`docs/spec/content/reload.md` §1).

use crate::digest::{self, TableDigests};
use crate::index::{PortalsByMap, PortalsOn};
use crate::kinds::map::MapDef;
use crate::kinds::portal::PortalDef;
use crate::kinds::world::WorldSettings;
use crate::reload::ContentKind;
use crate::source::Source;
use crate::table::{Same, Table};
use core::fmt;
use ids::{MapId, PortalId};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// The number of a content version: 1 for the content a server starts with, one more for each committed change. A
/// rollback is a change too: it gets a new number (decision D43).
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

    /// The version after this one.
    #[must_use]
    pub const fn next(self) -> Self {
        Self(self.0.saturating_add(1))
    }
}

impl fmt::Display for ContentVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// One version of the content: its number, its digest, the files it was built from ([`Source`]), a table per kind and
/// the derived indexes, each table and index in an `Arc` that a later version shares when it is equal
/// ([`crate::prepare`]). Everything in it is checked ([`crate::Problem`] lists what is refused), immutable and not
/// `Clone`: code reads definitions by borrowing them for one step (through a [`crate::View`]) and keeps only their
/// IDs. Its debug text is its number and digest: what it holds is read through a view.
pub struct Content {
    version: ContentVersion,
    source: Source,
    maps: Arc<Table<MapDef>>,
    portals: Arc<Table<PortalDef>>,
    world: Arc<WorldSettings>,
    portals_by_map: Arc<PortalsByMap>,
    digests: TableDigests,
    /// [`Content::digest`], computed when the version is made, off the shard threads.
    digest: u64,
}

/// The parts [`Content::new`] puts together.
pub(crate) struct Parts {
    pub version: ContentVersion,
    pub source: Source,
    pub maps: Arc<Table<MapDef>>,
    pub portals: Arc<Table<PortalDef>>,
    pub world: Arc<WorldSettings>,
    pub portals_by_map: Arc<PortalsByMap>,
    pub digests: TableDigests,
}

impl fmt::Debug for Content {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Content")
            .field("version", &self.version)
            .field("digest", &format_args!("{:016x}", self.digest))
            .finish_non_exhaustive()
    }
}

impl Content {
    pub(crate) fn new(parts: Parts) -> Self {
        let Parts {
            version,
            source,
            maps,
            portals,
            world,
            portals_by_map,
            digests,
        } = parts;
        Self {
            version,
            source,
            maps,
            portals,
            world,
            portals_by_map,
            digest: digest::version(&digests),
            digests,
        }
    }

    /// Another version object of the same number holding the same files, tables and indexes (every `Arc` shared,
    /// nothing copied): for a host that starts the same content several times (the scenario runner's two runs) and
    /// must let each start's version go with that start, as [`crate::Versions`] lets released versions go.
    #[must_use]
    pub fn share(&self) -> Self {
        Self {
            version: self.version,
            source: self.source.share(),
            maps: Arc::clone(&self.maps),
            portals: Arc::clone(&self.portals),
            world: Arc::clone(&self.world),
            portals_by_map: Arc::clone(&self.portals_by_map),
            digests: self.digests,
            digest: self.digest,
        }
    }

    /// Its version.
    #[must_use]
    pub const fn version(&self) -> ContentVersion {
        self.version
    }

    /// The files it was built from.
    #[must_use]
    pub const fn source(&self) -> &Source {
        &self.source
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

    /// Every portal, in ID order.
    #[must_use]
    pub fn portals(&self) -> &Table<PortalDef> {
        &self.portals
    }

    /// A portal.
    #[must_use]
    pub fn portal(&self, id: PortalId) -> Option<&PortalDef> {
        self.portals.get(id)
    }

    /// The portals that stand on a map, in ID order (the index [`PortalsByMap`]).
    #[must_use]
    pub fn portals_on(&self, map: MapId) -> PortalsOn<'_> {
        PortalsOn::new(&self.portals, self.portals_by_map.on(map))
    }

    /// The world settings.
    #[must_use]
    pub fn world(&self) -> &WorldSettings {
        &self.world
    }

    /// A digest of everything this version defines (decision D50): FNV-1a over the digests of its tables (maps, with
    /// the digest of each map's grid; portals; the world settings). Two versions that differ in any definition or any
    /// cell have different digests (but for a 64-bit collision); the same content has the same one, whether it was
    /// loaded, built in code or reached by any sequence of changes. A recording names the content it was made on
    /// with it (`docs/spec/toolkit/recorder.md`).
    ///
    /// Each table's digest is computed once, when the table is made (a table a version shares keeps its digest), and
    /// each grid's once, when its file is read; tables hash the debug text of their definitions, so the digest is
    /// deterministic within a build and a rename of a field changes it, as it changes a recording's `<` lines.
    #[must_use]
    pub const fn digest(&self) -> u64 {
        self.digest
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

    /// Whether this version shares a kind's table with `other` (the same `Arc`, not only equal definitions).
    #[must_use]
    pub fn shares_table_with(&self, other: &Self, kind: ContentKind) -> bool {
        match kind {
            ContentKind::Map => Arc::ptr_eq(&self.maps, &other.maps),
            ContentKind::Portal => Arc::ptr_eq(&self.portals, &other.portals),
            ContentKind::World => Arc::ptr_eq(&self.world, &other.world),
        }
    }

    /// An estimate of the heap bytes this version holds: its files' bytes, their parsed documents, its tables, its
    /// indexes and the map of its files, each shared allocation counted once (allocator overhead is not counted).
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.own_bytes() + self.pieces().values().sum::<usize>()
    }

    /// What [`Content::heap_bytes`] counts that `other` does not share with it: the cost of keeping this version
    /// beside `other` (`content_version_unshared_bytes`, decision D53).
    #[must_use]
    pub fn unshared_bytes(&self, other: &Self) -> usize {
        let theirs: BTreeSet<usize> = other.pieces().into_keys().collect();
        self.own_bytes()
            + self
                .pieces()
                .into_iter()
                .filter(|(address, _)| !theirs.contains(address))
                .map(|(_, bytes)| bytes)
                .sum::<usize>()
    }

    /// The bytes that are this version's alone: the map of its files.
    fn own_bytes(&self) -> usize {
        self.source.len() * (size_of::<Arc<str>>() + size_of::<usize>() * 2)
    }

    /// Every shared allocation it holds: its address and its bytes.
    fn pieces(&self) -> BTreeMap<usize, usize> {
        let mut pieces = BTreeMap::new();
        let mut add = |address: usize, bytes: usize| {
            pieces.insert(address, bytes);
        };
        for (path, file) in self.source.entries() {
            add(address(path), path.len());
            add(address(file), size_of_val(&**file) + file.parsed_bytes());
            add(address(&file.bytes), file.bytes.len());
            if let Some(Ok(grid)) = file.grid_if_read() {
                add(address(grid), size_of_val(&**grid) + grid.index_bytes());
            }
        }
        add(address(&self.maps), self.maps.len() * size_of::<MapDef>());
        add(address(&self.portals), self.portals.len() * size_of::<PortalDef>());
        add(address(&self.world), size_of::<WorldSettings>());
        add(address(&self.portals_by_map), self.portals_by_map.heap_bytes());
        pieces
    }

    /// Takes `other`'s table wherever it is equal to this version's (and an index whose inputs are all shared then),
    /// and `other`'s files when this version has the same ones (a rollback): the files and the tables then hold the
    /// same allocations, a grid's bytes included.
    pub(crate) fn share_tables_of(&mut self, other: &Self) {
        if self.source.same_files(&other.source) {
            self.source = Source::from_files(other.source.entries().clone());
        }
        if self.maps.same(&other.maps) {
            self.maps = Arc::clone(&other.maps);
            self.digests.maps = other.digests.maps;
        }
        if self.portals.same(&other.portals) {
            self.portals = Arc::clone(&other.portals);
            self.digests.portals = other.digests.portals;
            self.portals_by_map = Arc::clone(&other.portals_by_map);
        }
        if self.world.same(&other.world) {
            self.world = Arc::clone(&other.world);
            self.digests.world = other.digests.world;
        }
    }

    pub(crate) const fn maps_arc(&self) -> &Arc<Table<MapDef>> {
        &self.maps
    }

    pub(crate) const fn portals_arc(&self) -> &Arc<Table<PortalDef>> {
        &self.portals
    }

    pub(crate) const fn world_arc(&self) -> &Arc<WorldSettings> {
        &self.world
    }

    pub(crate) const fn portals_by_map_arc(&self) -> &Arc<PortalsByMap> {
        &self.portals_by_map
    }

    pub(crate) const fn digests(&self) -> TableDigests {
        self.digests
    }
}

/// The address of an `Arc`'s allocation: what tells a shared allocation from an equal one.
fn address<T: ?Sized>(arc: &Arc<T>) -> usize {
    Arc::as_ptr(arc).cast::<u8>().addr()
}
