//! The content digest (`docs/spec/content/reload.md` §1, decision D50): one 64-bit FNV-1a hash per table and per grid,
//! and the version's over the tables'. A table a new version shares keeps its digest, so a reload hashes only what
//! changed.

use crate::data::{Data, DataDigests};
use crate::kinds::map::MapDef;
use crate::kinds::portal::PortalDef;
use crate::kinds::world::{AllSettings, WorldSettings};
use crate::table::Table;
use core::fmt::{self, Write as _};
use ids::MapId;

/// The FNV-1a hash of some bytes: what a grid's digest is, and what the change log names a file's bytes by.
#[must_use]
pub fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash = Fnv1a::new();
    hash.bytes(bytes);
    hash.finish()
}

/// The digest of the maps table: each map's fields, and the digest of the grid it walks on (each grid's bytes were
/// hashed once, when it was read).
pub(crate) fn maps(maps: &Table<MapDef>) -> u64 {
    let mut digest = Fnv1a::new();
    for map in maps {
        let _ = write!(
            digest,
            "map {} {} {} {} {:?} {:?} {:016x} ",
            map.id().get(),
            map.client_map().get(),
            map.name_id(),
            map.music(),
            map.flags(),
            map.linked().map(MapId::get),
            map.grid().digest()
        );
    }
    digest.finish()
}

/// The digest of the portals table: each portal's debug text, in ID order.
pub(crate) fn portals(portals: &Table<PortalDef>) -> u64 {
    let mut digest = Fnv1a::new();
    for portal in portals {
        let _ = write!(digest, "portal {portal:?} ");
    }
    digest.finish()
}

/// The digest of the world settings: the text of every setting, the base speeds included.
pub(crate) fn world(world: &WorldSettings) -> u64 {
    let mut digest = Fnv1a::new();
    let _ = write!(digest, "world {:?}", AllSettings(world));
    digest.finish()
}

/// The digest of a version: over its tables' digests, in a fixed order.
pub(crate) fn version(tables: &TableDigests, data: &DataDigests) -> u64 {
    let mut digest = Fnv1a::new();
    let _ = write!(
        digest,
        "maps {:016x} portals {:016x} world {:016x}",
        tables.maps, tables.portals, tables.world
    );
    Data::version_digest(data, &mut digest);
    digest.finish()
}

/// The digest of each table of a version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct TableDigests {
    pub maps: u64,
    pub portals: u64,
    pub world: u64,
}

/// The 64-bit FNV-1a hash, fed bytes or formatted text (no allocation).
pub(crate) struct Fnv1a(u64);

impl Fnv1a {
    pub(crate) const fn new() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }

    pub(crate) fn bytes(&mut self, bytes: &[u8]) {
        for &byte in bytes {
            self.0 ^= u64::from(byte);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    pub(crate) const fn finish(&self) -> u64 {
        self.0
    }
}

impl fmt::Write for Fnv1a {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        self.bytes(text.as_bytes());
        Ok(())
    }
}
