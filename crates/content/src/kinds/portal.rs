//! The `portal` kind: a cell of one map that leads to another (or the same) map.

use crate::grid::CellPos;
use crate::table::Definition;
use ids::{MapId, PortalId, PortalType};
use serde::{Deserialize, Serialize};

/// A portal document as written (`portals/*.toml`, one `[[portal]]` per portal; `docs/spec/content/format.md`).
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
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
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub to_x: Option<u16>,
    /// The row it leads to.
    #[serde(default, skip_serializing_if = "Option::is_none")]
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

/// A portal definition. Not `Clone`: live state holds its [`PortalId`]. Two are equal when every field is.
#[derive(Debug, PartialEq, Eq)]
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

impl crate::table::Same for PortalDef {
    fn same(&self, other: &Self) -> bool {
        self == other
    }
}

impl Definition for PortalDef {
    type Id = PortalId;

    fn id(&self) -> PortalId {
        self.id
    }
}
