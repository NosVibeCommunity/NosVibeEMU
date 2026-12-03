//! The `portal` kind: a cell of one map that leads to another (or the same) map.

use crate::grid::CellPos;

use ids::{MapId, PortalId, PortalType};
use serde::Deserialize;

/// A portal document as written (`portals/*.toml`, one `[[portal]]` per portal; `docs/spec/content/format.md`).
#[derive(Debug, Deserialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PortalDoc {
    /// The portal's number.
    pub id: u32,
    /// The map it stands on.
    pub map: u16,
    /// Its column.
    pub x: u16,
    /// Its row.
    pub y: u16,
    /// The map it leads to.
    pub to_map: u16,
    /// The column it leads to; with `to_y`, or neither for a random walkable cell.
    #[serde(default)]
    pub to_x: Option<u16>,
    /// The row it leads to.
    #[serde(default)]
    pub to_y: Option<u16>,
    /// The client's portal type code (`gp`).
    #[serde(rename = "type")]
    pub kind: i8,
    /// Whether it is shown as disabled (`gp`).
    #[serde(default)]
    pub disabled: bool,
}

/// Where a portal leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    /// A fixed cell.
    Cell {
        /// The map.
        map: MapId,
        /// The cell, walkable.
        cell: CellPos,
    },
    /// A random walkable cell of the map, chosen when the portal is taken. Source: reference server, portal trigger
    /// (a destination of `-1, -1`).
    Random {
        /// The map.
        map: MapId,
    },
}

impl Destination {
    /// The map it leads to.
    #[must_use]
    pub const fn map(self) -> MapId {
        match self {
            Self::Cell { map, .. } | Self::Random { map } => map,
        }
    }
}

/// A portal definition. Not `Clone`: live state holds its [`PortalId`].
#[derive(Debug)]
pub struct PortalDef {
    id: PortalId,
    map: MapId,
    cell: CellPos,
    destination: Destination,
    kind: PortalType,
    disabled: bool,
}

impl PortalDef {
    /// A portal from a checked document (both destination coordinates or neither).
    pub(crate) fn new(doc: &PortalDoc) -> Self {
        let to_map = MapId::new(doc.to_map);
        Self {
            id: PortalId::new(doc.id),
            map: MapId::new(doc.map),
            cell: CellPos::new(doc.x, doc.y),
            destination: match (doc.to_x, doc.to_y) {
                (Some(x), Some(y)) => Destination::Cell {
                    map: to_map,
                    cell: CellPos::new(x, y),
                },
                _ => Destination::Random { map: to_map },
            },
            kind: PortalType::new(doc.kind),
            disabled: doc.disabled,
        }
    }

    /// Its ID.
    #[must_use]
    pub const fn id(&self) -> PortalId {
        self.id
    }

    /// The map it stands on.
    #[must_use]
    pub const fn map(&self) -> MapId {
        self.map
    }

    /// The cell it stands on, walkable.
    #[must_use]
    pub const fn cell(&self) -> CellPos {
        self.cell
    }

    /// Where it leads.
    #[must_use]
    pub const fn destination(&self) -> Destination {
        self.destination
    }

    /// The client's type code.
    #[must_use]
    pub const fn kind(&self) -> PortalType {
        self.kind
    }

    /// Whether it is shown as disabled.
    #[must_use]
    pub const fn is_disabled(&self) -> bool {
        self.disabled
    }
}

/// The portal table: every portal, grouped by the map it stands on (a derived order whose only input is each
/// portal's map), with an index by ID.
#[derive(Debug)]
pub struct Portals {
    /// Ordered by (map, portal ID).
    rows: Box<[PortalDef]>,
    /// Ordered by ID: each portal's index in `rows`.
    by_id: Box<[(PortalId, u32)]>,
}

impl Portals {
    /// The table of portals whose IDs are all different (the assembly checks this before).
    pub(crate) fn new(mut rows: Vec<PortalDef>) -> Self {
        rows.sort_unstable_by_key(|portal| (portal.map, portal.id));
        // Content describes a few thousand portals, far below `u32::MAX`.
        let mut by_id: Vec<(PortalId, u32)> = rows
            .iter()
            .zip(0u32..)
            .map(|(portal, index)| (portal.id, index))
            .collect();
        by_id.sort_unstable_by_key(|&(id, _)| id);
        debug_assert!(by_id.windows(2).all(|pair| pair[0].0 < pair[1].0));
        Self {
            rows: rows.into_boxed_slice(),
            by_id: by_id.into_boxed_slice(),
        }
    }

    /// The portal with this ID.
    #[must_use]
    pub fn get(&self, id: PortalId) -> Option<&PortalDef> {
        let found = self.by_id.binary_search_by_key(&id, |&(id, _)| id).ok()?;
        let &(_, index) = self.by_id.get(found)?;
        self.rows.get(usize::try_from(index).ok()?)
    }

    /// The portals that stand on a map, in ID order.
    #[must_use]
    pub fn on_map(&self, map: MapId) -> &[PortalDef] {
        let start = self.rows.partition_point(|portal| portal.map < map);
        let end = start
            + self
                .rows
                .get(start..)
                .map_or(0, |rest| rest.partition_point(|portal| portal.map == map));
        self.rows.get(start..end).unwrap_or_default()
    }

    /// Every portal, by map, then by ID.
    pub fn iter(&self) -> core::slice::Iter<'_, PortalDef> {
        self.rows.iter()
    }

    /// How many portals.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}
