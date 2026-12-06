//! The content digest (`docs/spec/content/reload.md` §1, decision D50): one 64-bit FNV-1a hash per table and per grid,
//! and the version's over the tables'. A table a new version shares keeps its digest, so a reload hashes only what
//! changed.

use crate::data::{Data, DataDigests};
use crate::kinds::map::MapDef;
use crate::kinds::portal::PortalDef;
use crate::kinds::world::{AllSettings, WorldSettings};
use crate::table::Table;
use core::fmt::Write as _;
use ids::MapId;

pub(crate) use content_kinds::digest::Fnv1a;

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
