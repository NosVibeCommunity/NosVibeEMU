//! Derived indexes (`docs/spec/content/reload.md` §1, decision D55): data computed from tables, declared with the parts
//! it is computed from. [`crate::prepare`] rebuilds an index only when one of its inputs changed, and otherwise shares
//! the current version's.

use crate::kinds::portal::PortalDef;
use crate::reload::ContentPart;
use crate::table::Table;
use ids::{MapId, PortalId};

/// An index: its name and the parts it is computed from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IndexDecl {
    /// Its name, in reports.
    pub name: &'static str,
    /// The parts it is computed from: when none of them changed, a new version shares the index.
    pub inputs: &'static [ContentPart],
}

/// Every index of a version. The game-data indexes are built with the one table they are computed from (a table is
/// new exactly when its input changed, so they follow D55 by construction): tattoo designs by skill
/// (`Tattoos::design_of_skill`), shell options by grade and item kind (`Shells::options_for`), what carving gives
/// at each level (`Runes::level`); the coverage report and the tattoo effects are rebuilt when one of their inputs is a
/// new table.
pub const INDEXES: [IndexDecl; 6] = [
    PortalsByMap::DECL,
    IndexDecl {
        name: "tattoo designs by skill",
        inputs: &[ContentPart::Tattoos],
    },
    IndexDecl {
        name: "shell options by grade and item kind",
        inputs: &[ContentPart::Shells],
    },
    IndexDecl {
        name: "runes by level",
        inputs: &[ContentPart::Runes],
    },
    IndexDecl {
        name: "coverage report",
        inputs: &[
            ContentPart::ItemStats,
            ContentPart::Cards,
            ContentPart::Skills,
            ContentPart::Monsters,
            ContentPart::Runes,
            ContentPart::Tattoos,
        ],
    },
    IndexDecl {
        name: "tattoo effects",
        inputs: &[ContentPart::Skills, ContentPart::Tattoos],
    },
];

/// The portals standing on each map, in ID order.
#[derive(Debug, PartialEq, Eq)]
pub struct PortalsByMap {
    /// Sorted by (map, portal ID): the map and the portal's position in the portal table.
    entries: Box<[(MapId, u32)]>,
}

impl PortalsByMap {
    /// Its declaration: computed from the portals alone (their map and ID).
    pub const DECL: IndexDecl = IndexDecl {
        name: "portals by map",
        inputs: &[ContentPart::Portals],
    };

    /// The index of a portal table.
    pub(crate) fn build(portals: &Table<PortalDef>) -> Self {
        // Content describes a few thousand portals, far below `u32::MAX`.
        let mut entries: Vec<(MapId, PortalId, u32)> = portals
            .iter()
            .zip(0u32..)
            .map(|(portal, index)| (portal.map(), portal.id(), index))
            .collect();
        entries.sort_unstable();
        Self {
            entries: entries.into_iter().map(|(map, _, index)| (map, index)).collect(),
        }
    }

    /// The positions in the portal table of the portals on a map, in ID order.
    pub(crate) fn on(&self, map: MapId) -> &[(MapId, u32)] {
        let start = self.entries.partition_point(|&(on, _)| on < map);
        let end = start
            + self
                .entries
                .get(start..)
                .map_or(0, |rest| rest.partition_point(|&(on, _)| on == map));
        self.entries.get(start..end).unwrap_or_default()
    }

    /// The heap bytes it holds.
    pub(crate) fn heap_bytes(&self) -> usize {
        self.entries.len() * size_of::<(MapId, u32)>()
    }
}

/// The portals on one map, in ID order ([`crate::Content::portals_on`]). Allocates nothing.
#[derive(Clone, Debug)]
pub struct PortalsOn<'c> {
    table: &'c Table<PortalDef>,
    entries: core::slice::Iter<'c, (MapId, u32)>,
}

impl<'c> PortalsOn<'c> {
    pub(crate) fn new(table: &'c Table<PortalDef>, entries: &'c [(MapId, u32)]) -> Self {
        Self {
            table,
            entries: entries.iter(),
        }
    }
}

impl<'c> Iterator for PortalsOn<'c> {
    type Item = &'c PortalDef;

    fn next(&mut self) -> Option<&'c PortalDef> {
        // Every entry is a position in the table it was built from (the version holds both).
        let &(_, index) = self.entries.next()?;
        self.table.row(usize::try_from(index).ok()?)
    }

    fn size_hint(&self) -> (usize, Option<usize>) {
        self.entries.size_hint()
    }
}

impl ExactSizeIterator for PortalsOn<'_> {}

impl DoubleEndedIterator for PortalsOn<'_> {
    fn next_back(&mut self) -> Option<Self::Item> {
        let &(_, index) = self.entries.next_back()?;
        self.table.row(usize::try_from(index).ok()?)
    }
}
