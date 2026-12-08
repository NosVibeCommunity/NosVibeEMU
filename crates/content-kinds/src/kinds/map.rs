//! The `map` kind: a map of the game world and its grid.

use crate::grid::Grid;
use crate::table::Definition;
use ids::MapId;
use serde::{Deserialize, Serialize};
use std::sync::Arc;

/// A map document as written (`maps/*.toml`, one `[[map]]` per map; `docs/spec/content/format.md`).
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct MapDoc {
    /// The map's number.
    pub id: u16,
    /// The client's map this one is drawn as, whose grid it walks on (`grids/<client_map>.bin`); the map's own number
    /// when absent. Several maps may share one client map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub client_map: Option<u16>,
    /// The name the client shows, by its text ID (`c_map`).
    pub name_id: u32,
    /// The music the client plays (`at`).
    pub music: u32,
    /// Its flags.
    #[serde(default)]
    pub flags: Vec<MapFlag>,
    /// The map whose players this one's hear and see, and the other way round (the town and its sea twin): both name
    /// each other. Absent for nearly every map.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linked: Option<u16>,
}

impl MapDoc {
    /// A map that is its own client map, with no flags.
    #[must_use]
    pub fn new(id: u16, name_id: u32, music: u32) -> Self {
        Self {
            id,
            client_map: None,
            name_id,
            music,
            flags: Vec::new(),
            linked: None,
        }
    }
}

/// A flag of a map, as written in its document.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum MapFlag {
    /// `base`: one of the world's permanent maps (as opposed to an instance). A character's position is saved only
    /// on a base map. Source: reference server, map flags (`IS_BASE_MAP`) and its walk handler.
    Base,
    /// `faction`: a map of the two factions (Act 4), where a player's `in` shows its faction. Source: reference
    /// server, the player `in` (its faction on `ACT_4` maps without `FACTION_MAP_DISABLED`).
    Faction,
}

/// The flags of a map.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub struct MapFlags {
    base: bool,
    faction: bool,
}

/// `base` always, a later flag only when set: the content's digest hashes this text (`Content::digest`), and a map
/// without the later flags keeps the digest it had before they existed.
impl core::fmt::Debug for MapFlags {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        let mut out = f.debug_struct("MapFlags");
        out.field("base", &self.base);
        if self.faction {
            out.field("faction", &self.faction);
        }
        out.finish()
    }
}

impl MapFlags {
    /// Whether the map is a base map ([`MapFlag::Base`]).
    #[must_use]
    pub const fn is_base(self) -> bool {
        self.base
    }

    /// Whether the map is a map of the factions ([`MapFlag::Faction`]).
    #[must_use]
    pub const fn is_faction(self) -> bool {
        self.faction
    }

    pub fn from_list(flags: &[MapFlag]) -> Self {
        let mut set = Self::default();
        for flag in flags {
            match flag {
                MapFlag::Base => set.base = true,
                MapFlag::Faction => set.faction = true,
            }
        }
        set
    }
}

/// A map definition. Not `Clone`: live state holds its [`MapId`].
///
/// Its fields form two parts of the content (`docs/spec/content/reload.md` §2, decision D36): the grid part
/// ([`crate::reload::ContentPart::MapGrid`]: the client map and its grid) and the attributes
/// ([`crate::reload::ContentPart::MapAttributes`]: name, music, flags, linked map). Two definitions are equal when both
/// parts are (inside the crate: a reader outside compares the part a view gives it, [`MapAttributesRef`] or the grid);
/// a grid compares by its cells, not by where they are stored. Its debug text shows its attributes only: the grid part
/// is read through a view that declares it.
pub struct MapDef {
    id: MapId,
    client_map: MapId,
    grid: Arc<Grid>,
    name_id: u32,
    music: u32,
    flags: MapFlags,
    linked: Option<MapId>,
}

impl core::fmt::Debug for MapDef {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("MapDef")
            .field("id", &self.id)
            .field("name_id", &self.name_id)
            .field("music", &self.music)
            .field("flags", &self.flags)
            .field("linked", &self.linked)
            .finish_non_exhaustive()
    }
}

impl MapDef {
    pub fn new(doc: &MapDoc, grid: Arc<Grid>) -> Self {
        Self {
            id: MapId::new(doc.id),
            client_map: MapId::new(doc.client_map.unwrap_or(doc.id)),
            grid,
            name_id: doc.name_id,
            music: doc.music,
            flags: MapFlags::from_list(&doc.flags),
            linked: doc.linked.map(MapId::new),
        }
    }

    /// Its ID.
    #[must_use]
    pub const fn id(&self) -> MapId {
        self.id
    }

    /// The client's map it is drawn as: the number `at` sends (`content::View::client_map` outside the crate).
    #[must_use]
    pub const fn client_map(&self) -> MapId {
        self.client_map
    }

    /// Its grid, shared with every map of the same client map. Readers outside the crate reach it through a view
    /// (`content::View::grid`), which needs the grid part declared.
    #[must_use]
    pub fn grid(&self) -> &Grid {
        &self.grid
    }

    /// The text ID of its name (`c_map`).
    #[must_use]
    pub const fn name_id(&self) -> u32 {
        self.name_id
    }

    /// Its music (`at`).
    #[must_use]
    pub const fn music(&self) -> u32 {
        self.music
    }

    /// Its flags.
    #[must_use]
    pub const fn flags(&self) -> MapFlags {
        self.flags
    }

    /// The map linked to this one: the players of each see those of the other (`docs/spec/world/visibility.md` §1).
    /// Validation makes the link mutual, between two base maps.
    #[must_use]
    pub const fn linked(&self) -> Option<MapId> {
        self.linked
    }

    /// Whether the grid part is the same: the same client map, with the same cells.
    pub fn same_grid(&self, other: &Self) -> bool {
        self.client_map == other.client_map && self.grid == other.grid
    }

    /// Whether the attributes are the same: name, music, flags and linked map.
    pub fn same_attributes(&self, other: &Self) -> bool {
        self.name_id == other.name_id
            && self.music == other.music
            && self.flags == other.flags
            && self.linked == other.linked
    }
}

impl crate::table::Same for MapDef {
    fn same(&self, other: &Self) -> bool {
        self.id == other.id && self.same_grid(other) && self.same_attributes(other)
    }
}

/// A map's attributes ([`crate::reload::ContentPart::MapAttributes`]: name, music, flags, linked map), as a view gives
/// them (`content::View::map`): two compare equal when the attributes of the same map are, whatever its grid, and its
/// debug text shows nothing else. Borrowed from the version for one step.
#[derive(Clone, Copy)]
pub struct MapAttributesRef<'c>(&'c MapDef);

impl<'c> MapAttributesRef<'c> {
    pub const fn new(map: &'c MapDef) -> Self {
        Self(map)
    }

    /// The map's ID.
    #[must_use]
    pub const fn id(self) -> MapId {
        self.0.id
    }

    /// The text ID of its name (`c_map`).
    #[must_use]
    pub const fn name_id(self) -> u32 {
        self.0.name_id
    }

    /// Its music (`at`).
    #[must_use]
    pub const fn music(self) -> u32 {
        self.0.music
    }

    /// Its flags.
    #[must_use]
    pub const fn flags(self) -> MapFlags {
        self.0.flags
    }

    /// The map linked to this one ([`MapDef::linked`]).
    #[must_use]
    pub const fn linked(self) -> Option<MapId> {
        self.0.linked
    }
}

impl PartialEq for MapAttributesRef<'_> {
    fn eq(&self, other: &Self) -> bool {
        self.0.id == other.0.id && self.0.same_attributes(other.0)
    }
}

impl Eq for MapAttributesRef<'_> {}

impl core::fmt::Debug for MapAttributesRef<'_> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        // The definition's own debug text shows the attributes only.
        self.0.fmt(f)
    }
}

impl Definition for MapDef {
    type Id = MapId;

    fn id(&self) -> MapId {
        self.id
    }
}
