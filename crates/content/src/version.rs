//! [`Content`]: one immutable version of all game content.

use crate::kinds::map::MapDef;
use crate::kinds::portal::Portals;
use crate::kinds::world::WorldSettings;
use crate::table::Table;
use core::fmt::{self, Write as _};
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
    /// [`Content::digest`], computed when the version is made (loaded or built), off the shard threads.
    digest: u64,
}

impl Content {
    pub(crate) fn new(
        version: ContentVersion,
        maps: Arc<Table<MapDef>>,
        portals: Arc<Portals>,
        world: Arc<WorldSettings>,
    ) -> Self {
        let digest = digest(&maps, &portals, &world);
        Self {
            version,
            maps,
            portals,
            world,
            digest,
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

    /// A digest of everything this version defines: each map (ID, client map, name, music, flags, linked map), each
    /// client map's grid (its size and cells), each portal, and the world settings, in table order. Two versions that
    /// differ in any definition or any cell have different digests (but for a 64-bit collision); the same content
    /// loaded twice has the same one. A recording names the content it was made on with it
    /// (`docs/spec/toolkit/recorder.md`).
    ///
    /// FNV-1a over the grids' bytes and the other definitions' debug text: deterministic within a build, so a rename of
    /// a definition's field changes it, as it changes a recording's `<` lines. Computed once, when the version is made
    /// (the loader's or the builder's thread, never a shard's), each grid hashed once however many maps share it.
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
}

/// [`Content::digest`] of the parts of a version.
fn digest(maps: &Table<MapDef>, portals: &Portals, world: &WorldSettings) -> u64 {
    let mut digest = Fnv1a::new();
    // Each client map's grid once, in client-map order (maps of one client map share it).
    let mut grids = BTreeMap::new();
    for map in maps.iter() {
        let _ = write!(
            digest,
            "map {} {} {} {} {:?} {:?} ",
            map.id().get(),
            map.client_map().get(),
            map.name_id(),
            map.music(),
            map.flags(),
            map.linked().map(MapId::get)
        );
        grids.entry(map.client_map()).or_insert_with(|| map.grid());
    }
    for (client_map, grid) in grids {
        let _ = write!(digest, "grid {} {} {} ", client_map.get(), grid.width(), grid.height());
        digest.bytes(grid.cells());
    }
    for portal in portals.iter() {
        let _ = write!(digest, "portal {portal:?} ");
    }
    let _ = write!(digest, "world {world:?}");
    digest.finish()
}

/// The 64-bit FNV-1a hash, fed bytes or formatted text (no allocation).
struct Fnv1a(u64);

impl Fnv1a {
    const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    const fn finish(&self) -> u64 {
        self.0
    }
}

impl fmt::Write for Fnv1a {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.bytes(text.as_bytes());
        Ok(())
    }
}
