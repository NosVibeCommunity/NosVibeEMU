//! The probe's mutations (`docs/spec/content/reload.md` §3, decision D47): one change set per part, built on the files
//! of a version's source (documents edited by key, grid bytes by offset), so applying them also runs
//! [`crate::prepare`]. Every mutation is accepted by `prepare` and changes exactly its part.
//!
//! They pick their place generically ([`focus`]), so they run on the synthetic content and on the full content alike.

use crate::grid::{CellFlags, CellPos, Grid};
use crate::kinds::map::MapDef;
use crate::kinds::portal::Destination;
use crate::reload::ContentPart;
use crate::source::{ChangeSet, GRIDS_FOLDER, MAPS_FOLDER, PORTALS_FOLDER, Source, WORLD_FILE, grid_path};
use crate::version::Content;
use core::fmt;
use ids::{Class, MapId, PortalId};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// Where the mutations act: a base map with a portal, a walkable 3×3 square on it that no portal, destination or
/// world place uses (the probe puts its players there; [`mutation`] of [`ContentPart::MapGrid`] blocks it), and the
/// class whose base speed [`ContentPart::BaseSpeed`] changes (the probe players').
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Focus {
    /// The map.
    pub map: MapId,
    /// The top left cell of the square.
    pub square: CellPos,
    /// The probe players' class.
    pub class: Class,
}

impl Focus {
    /// The 9 cells of the square, row after row.
    pub fn cells(&self) -> impl Iterator<Item = CellPos> + '_ {
        (0..3).flat_map(move |dy| (0..3).map(move |dx| CellPos::new(self.square.x + dx, self.square.y + dy)))
    }

    /// Whether a cell is in the square.
    #[must_use]
    pub const fn contains(&self, cell: CellPos) -> bool {
        cell.x >= self.square.x && cell.x < self.square.x + 3 && cell.y >= self.square.y && cell.y < self.square.y + 3
    }
}

/// Why a mutation cannot be made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ProbeError {
    /// No document of the source defines it.
    NoDocument {
        /// `map` or `portal`.
        kind: &'static str,
        /// Its ID.
        id: u32,
    },
    /// A file of the source is not the document it should be (cannot happen for a checked version).
    BadFile(String),
    /// The content does not allow it (the reason).
    NotPossible(&'static str),
}

impl fmt::Display for ProbeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoDocument { kind, id } => write!(f, "no document defines {kind} {id}"),
            Self::BadFile(path) => write!(f, "{path} is not a document the probe can edit"),
            Self::NotPossible(reason) => f.write_str(reason),
        }
    }
}

impl std::error::Error for ProbeError {}

/// The focus of the mutations: the first base map (in ID order) with a portal and a walkable 3×3 square whose cells no
/// portal stands on or leads to and no world place uses, on any map drawn on the same grid.
#[must_use]
pub fn focus(content: &Content, class: Class) -> Option<Focus> {
    content
        .maps()
        .iter()
        .filter(|map| map.flags().is_base() && content.portals_on(map.id()).len() > 0)
        .find_map(|map| {
            let grid = map.grid();
            let pinned = pinned_on_grid(content, map.client_map());
            let fits = |x: u16, y: u16| {
                (0..3).all(|dy| {
                    (0..3).all(|dx| {
                        let cell = CellPos::new(x + dx, y + dy);
                        grid.is_walkable(cell) && !pinned.contains(&cell)
                    })
                })
            };
            let (width, height) = (grid.width(), grid.height());
            (0..height.saturating_sub(2))
                .flat_map(|y| (0..width.saturating_sub(2)).map(move |x| (x, y)))
                .find(|&(x, y)| fits(x, y))
                .map(|(x, y)| Focus {
                    map: map.id(),
                    square: CellPos::new(x, y),
                    class,
                })
        })
}

/// The change set that changes `part` around `focus` (an exhaustive match: a new part does not compile without its
/// mutation):
///
/// - `MapGrid`: the square's cells blocked in the focus map's grid, and the client map of another map changed
///   ([`client_map_swap`]) when one can be;
/// - `MapAttributes`: the focus map's music, and its link ([`link_partner`]): taken out when it has one, made when it
///   has none;
/// - `Portals`: on the focus map, a portal added, one moved, one disabled or enabled, and one removed (with fewer than
///   three portals, the first is moved and flipped, and the second removed);
/// - `WorldSettings`: the portal cooldown;
/// - `BaseSpeed`: the focus class's base speed.
///
/// # Errors
///
/// [`ProbeError`] when the content's files do not hold what the mutation edits.
pub fn mutation(part: ContentPart, content: &Content, focus: &Focus) -> Result<ChangeSet, ProbeError> {
    let mut edits = Edits::new(content.source());
    match part {
        ContentPart::MapGrid => {
            let map = content.map(focus.map).ok_or(ProbeError::NoDocument {
                kind: "map",
                id: u32::from(focus.map.get()),
            })?;
            let path = grid_path(map.client_map());
            let mut bytes = map.grid().to_bytes();
            let width = usize::from(map.grid().width());
            for cell in focus.cells() {
                let index = Grid::HEADER_LEN + usize::from(cell.y) * width + usize::from(cell.x);
                if let Some(byte) = bytes.get_mut(index) {
                    *byte |= CellFlags::NOT_WALKABLE;
                }
            }
            edits.raw.write(path, bytes);
            if let Some((swapped, client_map)) = client_map_swap(content, focus) {
                let new_grid = grid_path(client_map);
                if content.source().file(&new_grid).is_none()
                    && let Some(own) = content
                        .map(swapped)
                        .and_then(|map| content.source().file(&grid_path(map.client_map())))
                {
                    // A copy of its own grid under the new number, sharing the bytes.
                    edits.raw.write(new_grid, Arc::clone(own));
                }
                let entry = edits.entry(MAPS_FOLDER, "map", u32::from(swapped.get()))?;
                entry.insert("client_map".into(), toml::Value::Integer(i64::from(client_map.get())));
            }
        }
        ContentPart::MapAttributes => {
            let entry = edits.entry(MAPS_FOLDER, "map", u32::from(focus.map.get()))?;
            let music = entry.get("music").and_then(toml::Value::as_integer).unwrap_or(0);
            entry.insert(
                "music".into(),
                toml::Value::Integer(other_value(music, i64::from(u32::MAX))),
            );
            // The link: taken out when the focus map has one, else made with its partner (both sides name each other).
            let linked = content.map(focus.map).and_then(MapDef::linked);
            if let Some(partner) = link_partner(content, focus) {
                for (map, other) in [(focus.map, partner), (partner, focus.map)] {
                    let entry = edits.entry(MAPS_FOLDER, "map", u32::from(map.get()))?;
                    if linked.is_some() {
                        entry.remove("linked");
                    } else {
                        entry.insert("linked".into(), toml::Value::Integer(i64::from(other.get())));
                    }
                }
            }
        }
        ContentPart::Portals => portals(&mut edits, content, focus)?,
        ContentPart::WorldSettings => {
            let portals = edits.table(WORLD_FILE, "portals")?;
            let cooldown = portals
                .get("cooldown_ms")
                .and_then(toml::Value::as_integer)
                .unwrap_or(0);
            portals.insert(
                "cooldown_ms".into(),
                toml::Value::Integer(other_value(cooldown, i64::from(u32::MAX))),
            );
        }
        ContentPart::BaseSpeed => {
            let speeds = edits.table(WORLD_FILE, "base_speed")?;
            let key = class_key(focus.class);
            let speed = speeds.get(key).and_then(toml::Value::as_integer).unwrap_or(1);
            speeds.insert(key.into(), toml::Value::Integer(other_value(speed, i64::from(u8::MAX))));
        }
    }
    edits.finish()
}

/// The map [`mutation`] of [`ContentPart::MapAttributes`] unlinks from the focus map or links to it: its linked map
/// when it has one, else the first base map (in ID order) other than the focus map, with no link, and not the map of
/// the start or the safe place (links join base maps, both naming each other: `format.md` §3).
#[must_use]
pub fn link_partner(content: &Content, focus: &Focus) -> Option<MapId> {
    if let Some(linked) = content.map(focus.map)?.linked() {
        return Some(linked);
    }
    let world = content.world();
    content
        .maps()
        .iter()
        .find(|map| {
            map.id() != focus.map
                && map.flags().is_base()
                && map.linked().is_none()
                && map.id() != world.start().map
                && map.id() != world.safe().map
        })
        .map(MapDef::id)
}

/// The map whose client map [`mutation`] of [`ContentPart::MapGrid`] changes, and its new client map: the first map
/// (in ID order) not drawn on the focus map's grid, with another grid file of the version of the same size, not the
/// focus map's, on which every cell the map's portals, the destinations into it and the world places use is walkable;
/// when the version has no such grid for any map (a grid no map uses is not read, `format.md` §1), the first such map
/// drawn on a copy of its own grid under the first client map number that has no grid file and no map
/// ([`mutation`] writes the copy).
#[must_use]
pub fn client_map_swap(content: &Content, focus: &Focus) -> Option<(MapId, MapId)> {
    let focus_client_map = content.map(focus.map)?.client_map();
    let grids: Vec<(MapId, Grid)> = content
        .source()
        .files()
        .filter_map(|(path, bytes)| {
            let number = path
                .strip_prefix(GRIDS_FOLDER)?
                .strip_prefix('/')?
                .strip_suffix(".bin")?;
            let client_map = MapId::new(number.parse().ok()?);
            let grid = Grid::from_file(Arc::clone(bytes)).ok()?;
            Some((client_map, grid))
        })
        .collect();
    let mut candidates = content
        .maps()
        .iter()
        .filter(|map| map.id() != focus.map && map.client_map() != focus_client_map);
    let other_grid = candidates.clone().find_map(|map| {
        let pinned = pinned_on_map(content, map.id());
        grids
            .iter()
            .find(|(client_map, grid)| {
                *client_map != map.client_map()
                    && *client_map != focus_client_map
                    && (grid.width(), grid.height()) == (map.grid().width(), map.grid().height())
                    && pinned.iter().all(|cell| grid.is_walkable(*cell))
            })
            .map(|(client_map, _)| (map.id(), *client_map))
    });
    other_grid.or_else(|| {
        let map = candidates.next()?;
        // No grid file, no map drawn as it, and no map of that number (which is drawn as itself by default).
        let free = (1..=u16::MAX).map(MapId::new).find(|&number| {
            content.source().file(&grid_path(number)).is_none()
                && !content.maps().contains(number)
                && content.maps().iter().all(|other| other.client_map() != number)
        })?;
        Some((map.id(), free))
    })
}

/// The change set that removes a map: its document, the portals on it and into it, and the links to it.
///
/// # Errors
///
/// [`ProbeError::NotPossible`] when the start or the safe place is on it; [`ProbeError`] when the files do not hold
/// what it edits.
pub fn remove_map(content: &Content, map: MapId) -> Result<ChangeSet, ProbeError> {
    let world = content.world();
    if world.start().map == map || world.safe().map == map {
        return Err(ProbeError::NotPossible("the start or the safe place is on the map"));
    }
    let mut edits = Edits::new(content.source());
    edits.remove_entry(MAPS_FOLDER, "map", u32::from(map.get()))?;
    for other in content.maps().iter().filter(|other| other.linked() == Some(map)) {
        edits
            .entry(MAPS_FOLDER, "map", u32::from(other.id().get()))?
            .remove("linked");
    }
    for portal in content
        .portals()
        .iter()
        .filter(|portal| portal.map() == map || portal.destination().map() == map)
    {
        edits.remove_entry(PORTALS_FOLDER, "portal", portal.id().get())?;
    }
    edits.finish()
}

/// The portal mutation (see [`mutation`]).
fn portals(edits: &mut Edits<'_>, content: &Content, focus: &Focus) -> Result<(), ProbeError> {
    let on: Vec<PortalId> = content.portals_on(focus.map).map(|portal| portal.id()).collect();
    let (&first, rest) = on
        .split_first()
        .ok_or(ProbeError::NotPossible("the focus map has no portal"))?;
    let grid = content
        .map(focus.map)
        .map(|map| map.grid())
        .ok_or(ProbeError::NoDocument {
            kind: "map",
            id: u32::from(focus.map.get()),
        })?;
    let taken: BTreeSet<CellPos> = content.portals_on(focus.map).map(|portal| portal.cell()).collect();
    let mut free = (0..grid.height())
        .flat_map(|y| (0..grid.width()).map(move |x| CellPos::new(x, y)))
        .filter(|&cell| grid.is_walkable(cell) && !taken.contains(&cell) && !focus.contains(cell));
    let (Some(added_at), Some(moved_to)) = (free.next(), free.next()) else {
        return Err(ProbeError::NotPossible("the focus map has no free walkable cell"));
    };
    let (flipped, removed) = match rest {
        [] => (first, None),
        [second] => (first, Some(*second)),
        [second, third, ..] => (*second, Some(*third)),
    };
    let path = edits.find(PORTALS_FOLDER, "portal", first.get())?;
    let id = content
        .portals()
        .iter()
        .map(|portal| portal.id().get())
        .max()
        .unwrap_or(0)
        + 1;
    let mut added = toml::Table::new();
    for (key, value) in [
        ("id", i64::from(id)),
        ("map", i64::from(focus.map.get())),
        ("x", i64::from(added_at.x)),
        ("y", i64::from(added_at.y)),
        ("to_map", i64::from(focus.map.get())),
        ("type", -1),
    ] {
        added.insert(key.into(), toml::Value::Integer(value));
    }
    edits.push_entry(&path, "portal", added)?;
    let moved = edits.entry(PORTALS_FOLDER, "portal", first.get())?;
    moved.insert("x".into(), toml::Value::Integer(i64::from(moved_to.x)));
    moved.insert("y".into(), toml::Value::Integer(i64::from(moved_to.y)));
    let flip = edits.entry(PORTALS_FOLDER, "portal", flipped.get())?;
    let disabled = flip.get("disabled").and_then(toml::Value::as_bool).unwrap_or(false);
    flip.insert("disabled".into(), toml::Value::Boolean(!disabled));
    if let Some(removed) = removed {
        edits.remove_entry(PORTALS_FOLDER, "portal", removed.get())?;
    }
    Ok(())
}

/// The cells of a map that must stay walkable: those its portals stand on, those portals lead to, and the start and
/// safe places on it.
fn pinned_on_map(content: &Content, map: MapId) -> BTreeSet<CellPos> {
    let mut cells: BTreeSet<CellPos> = content.portals_on(map).map(|portal| portal.cell()).collect();
    for portal in content.portals() {
        if let Destination::Cell { map: to, cell } = portal.destination()
            && to == map
        {
            cells.insert(cell);
        }
    }
    let world = content.world();
    for (on, cell) in [
        (world.start().map, world.start().cell),
        (world.safe().map, world.safe().cell),
    ] {
        if on == map {
            cells.insert(cell);
        }
    }
    cells
}

/// [`pinned_on_map`] of every map drawn on a client map's grid.
fn pinned_on_grid(content: &Content, client_map: MapId) -> BTreeSet<CellPos> {
    content
        .maps()
        .iter()
        .filter(|map| map.client_map() == client_map)
        .flat_map(|map| pinned_on_map(content, map.id()))
        .collect()
}

/// Another value than `value`, within `0..=max`: one more, or one less at the top.
const fn other_value(value: i64, max: i64) -> i64 {
    if value < max { value + 1 } else { value - 1 }
}

/// A class's key in `[base_speed]`.
const fn class_key(class: Class) -> &'static str {
    match class {
        Class::Adventurer => "adventurer",
        Class::Swordsman => "swordsman",
        Class::Archer => "archer",
        Class::Mage => "mage",
        Class::MartialArtist => "martial_artist",
    }
}

/// Documents of a source being edited: each file parsed once, written back once.
struct Edits<'s> {
    source: &'s Source,
    documents: BTreeMap<String, toml::Table>,
    /// The documents edited.
    edited: BTreeSet<String>,
    /// Files changed as bytes (grids).
    raw: ChangeSet,
}

impl<'s> Edits<'s> {
    fn new(source: &'s Source) -> Self {
        Self {
            source,
            documents: BTreeMap::new(),
            edited: BTreeSet::new(),
            raw: ChangeSet::new(),
        }
    }

    /// A document, parsed the first time.
    fn document(&mut self, path: &str) -> Result<&mut toml::Table, ProbeError> {
        if !self.documents.contains_key(path) {
            let bad = || ProbeError::BadFile(path.to_owned());
            let bytes = self.source.file(path).ok_or_else(bad)?;
            let text = core::str::from_utf8(bytes).map_err(|_| bad())?;
            let table: toml::Table = toml::from_str(text).map_err(|_| bad())?;
            self.documents.insert(path.to_owned(), table);
        }
        self.documents
            .get_mut(path)
            .ok_or_else(|| ProbeError::BadFile(path.to_owned()))
    }

    /// A table of a document (`[portals]` of `world.toml`).
    fn table(&mut self, path: &str, key: &str) -> Result<&mut toml::Table, ProbeError> {
        self.edited.insert(path.to_owned());
        self.document(path)?
            .get_mut(key)
            .and_then(toml::Value::as_table_mut)
            .ok_or_else(|| ProbeError::BadFile(path.to_owned()))
    }

    /// The entries (`[[map]]`, `[[portal]]`) of a document.
    fn entries(&mut self, path: &str, key: &str) -> Result<&mut Vec<toml::Value>, ProbeError> {
        let document = self.document(path)?;
        if !document.contains_key(key) {
            document.insert(key.into(), toml::Value::Array(Vec::new()));
        }
        document
            .get_mut(key)
            .and_then(toml::Value::as_array_mut)
            .ok_or_else(|| ProbeError::BadFile(path.to_owned()))
    }

    /// The path of the document of `folder` that defines entry `id`.
    fn find(&mut self, folder: &str, key: &str, id: u32) -> Result<String, ProbeError> {
        let prefix = format!("{folder}/");
        let paths: Vec<String> = self
            .source
            .files()
            .map(|(path, _)| path)
            .filter(|path| path.starts_with(&prefix) && path.ends_with(".toml"))
            .map(str::to_owned)
            .collect();
        for path in paths {
            if self.entries(&path, key)?.iter().any(|entry| has_id(entry, id)) {
                return Ok(path);
            }
        }
        let kind = if key == "map" { "map" } else { "portal" };
        Err(ProbeError::NoDocument { kind, id })
    }

    /// The entry `id` of `folder`'s documents.
    fn entry(&mut self, folder: &str, key: &str, id: u32) -> Result<&mut toml::Table, ProbeError> {
        let path = self.find(folder, key, id)?;
        self.edited.insert(path.clone());
        self.entries(&path, key)?
            .iter_mut()
            .find(|entry| has_id(entry, id))
            .and_then(toml::Value::as_table_mut)
            .ok_or(ProbeError::BadFile(path))
    }

    /// Removes the entry `id` of `folder`'s documents.
    fn remove_entry(&mut self, folder: &str, key: &str, id: u32) -> Result<(), ProbeError> {
        let path = self.find(folder, key, id)?;
        self.edited.insert(path.clone());
        self.entries(&path, key)?.retain(|entry| !has_id(entry, id));
        Ok(())
    }

    /// Adds an entry at the end of a document.
    fn push_entry(&mut self, path: &str, key: &str, entry: toml::Table) -> Result<(), ProbeError> {
        self.edited.insert(path.to_owned());
        self.entries(path, key)?.push(toml::Value::Table(entry));
        Ok(())
    }

    /// Every edited file.
    fn finish(self) -> Result<ChangeSet, ProbeError> {
        let mut changes = self.raw;
        for (path, document) in self.documents {
            if !self.edited.contains(&path) {
                continue;
            }
            let text = toml::to_string(&document).map_err(|_| ProbeError::BadFile(path.clone()))?;
            changes.write(path, text.into_bytes());
        }
        Ok(changes)
    }
}

/// Whether an entry has this `id`.
fn has_id(entry: &toml::Value, id: u32) -> bool {
    entry.get("id").and_then(toml::Value::as_integer) == Some(i64::from(id))
}
