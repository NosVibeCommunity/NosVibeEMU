//! [`Source`]: every file a content version was built from; [`ChangeSet`]: whole files changed, added or removed
//! (`docs/spec/content/reload.md` §1, decision D35).
//!
//! Paths are relative to the content root, `/` between folders (`maps/town.toml`), the same on every machine; maps of
//! paths iterate in byte order, so everything built from them is deterministic.

use crate::assemble::Located;
use crate::grid::{Grid, GridError};
use crate::kinds::format::{FORMAT, FormatDoc};
use crate::kinds::map::MapDoc;
use crate::kinds::portal::PortalDoc;
use crate::kinds::world::WorldDoc;
use crate::problem::{Location, Problem, Reason};
use core::fmt;
use ids::MapId;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;
use std::io;
use std::sync::{Arc, OnceLock};
use toml::Spanned;

/// The file that names the content format.
pub const FORMAT_FILE: &str = "content.toml";
/// The world settings file.
pub const WORLD_FILE: &str = "world.toml";
/// The folder of map documents.
pub const MAPS_FOLDER: &str = "maps";
/// The folder of portal documents.
pub const PORTALS_FOLDER: &str = "portals";
/// The folder of grids.
pub const GRIDS_FOLDER: &str = "grids";
/// The extension of a grid file.
pub const GRID_EXTENSION: &str = "bin";
/// The extension of a document.
const DOCUMENT_EXTENSION: &str = ".toml";

/// What a path of a content folder holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum FileKind {
    /// `content.toml`.
    Format,
    /// `world.toml`.
    World,
    /// `maps/<name>.toml`.
    Maps,
    /// `portals/<name>.toml`.
    Portals,
    /// `grids/<n>.bin`: the grid of client map `n`.
    Grid(MapId),
    /// Another file in `maps/`, `portals/` or `grids/` (another extension, a badly named grid, a subfolder's file).
    Unexpected,
    /// Not part of the content: another entry of the root (a README, `drawings/`), or a hidden name (`.` first).
    Other,
    /// Not a relative path inside the content folder (empty, absolute, `.` or `..`, a backslash).
    Bad,
}

impl FileKind {
    /// The kind of a path.
    pub fn of(path: &str) -> Self {
        let valid = !path.is_empty()
            && !path.contains('\\')
            && path
                .split('/')
                .all(|part| !part.is_empty() && part != "." && part != "..");
        if !valid {
            return Self::Bad;
        }
        match path {
            FORMAT_FILE => return Self::Format,
            WORLD_FILE => return Self::World,
            _ => {}
        }
        let Some((folder, name)) = path.split_once('/') else {
            return Self::Other;
        };
        if name.starts_with('.') {
            return Self::Other;
        }
        let nested = name.contains('/');
        match folder {
            MAPS_FOLDER if !nested && name.ends_with(DOCUMENT_EXTENSION) => Self::Maps,
            PORTALS_FOLDER if !nested && name.ends_with(DOCUMENT_EXTENSION) => Self::Portals,
            GRIDS_FOLDER if !nested => grid_number(name).map_or(Self::Unexpected, Self::Grid),
            MAPS_FOLDER | PORTALS_FOLDER | GRIDS_FOLDER => Self::Unexpected,
            _ => Self::Other,
        }
    }
}

/// The order of problems across files: the format, the world, then the files of maps, portals and grids (of any
/// kind: a wrong file of `maps/` comes with the maps), then anything else.
pub(crate) fn rank(path: &str) -> u8 {
    let folder = path.split_once('/').map_or(path, |(folder, _)| folder);
    match folder {
        FORMAT_FILE => 0,
        WORLD_FILE => 1,
        MAPS_FOLDER => 2,
        PORTALS_FOLDER => 3,
        GRIDS_FOLDER => 4,
        _ => 5,
    }
}

/// The client map a grid file is named for: `<n>.bin`, `n` a map number written without leading zeros.
fn grid_number(name: &str) -> Option<MapId> {
    let stem = name.strip_suffix(GRID_EXTENSION)?.strip_suffix('.')?;
    let canonical =
        !stem.is_empty() && stem.bytes().all(|byte| byte.is_ascii_digit()) && (stem == "0" || !stem.starts_with('0'));
    canonical.then(|| stem.parse().ok().map(MapId::new)).flatten()
}

/// The path of the grid file of a client map.
#[must_use]
pub fn grid_path(client_map: MapId) -> String {
    format!("{GRIDS_FOLDER}/{client_map}.{GRID_EXTENSION}")
}

/// A file of map documents.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct MapFile {
    #[serde(default)]
    map: Vec<Spanned<MapDoc>>,
}

/// A file of portal documents.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct PortalFile {
    #[serde(default)]
    portal: Vec<Spanned<PortalDoc>>,
}

/// A file of a version's source: its bytes, and what they were read as. Shared by every version whose file has the
/// same bytes, so a document is parsed once while its file does not change.
#[derive(Debug)]
pub(crate) struct SourceFile {
    pub bytes: Arc<[u8]>,
    pub parsed: Parsed,
}

/// What a file was read as.
#[derive(Debug)]
pub(crate) enum Parsed {
    /// `content.toml`, of the format this server reads.
    Format,
    /// `world.toml`.
    World(Located<WorldDoc>),
    /// A file of map documents, in file order.
    Maps(Box<[Located<MapDoc>]>),
    /// A file of portal documents, in file order.
    Portals(Box<[Located<PortalDoc>]>),
    /// A grid file, read the first time a map uses it (a grid no map uses is never read: `format.md` §1).
    Grid(OnceLock<Result<Arc<Grid>, GridError>>),
}

impl SourceFile {
    /// Reads a file of a known kind, or lists why it is refused. A grid is only kept: it is read when a map uses it.
    pub fn read(path: &str, kind: FileKind, bytes: Arc<[u8]>) -> Result<Self, Vec<Problem>> {
        let parsed = match kind {
            FileKind::Grid(_) => Parsed::Grid(OnceLock::new()),
            FileKind::Format => {
                read_format(path, &bytes)?;
                Parsed::Format
            }
            FileKind::World => {
                let (_, doc) = document::<WorldDoc>(path, &bytes)?;
                Parsed::World(Located {
                    location: Location::file(path),
                    doc,
                })
            }
            FileKind::Maps => {
                let (text, file) = document::<MapFile>(path, &bytes)?;
                Parsed::Maps(file.map.into_iter().map(|map| located(path, text, map)).collect())
            }
            FileKind::Portals => {
                let (text, file) = document::<PortalFile>(path, &bytes)?;
                Parsed::Portals(
                    file.portal
                        .into_iter()
                        .map(|portal| located(path, text, portal))
                        .collect(),
                )
            }
            FileKind::Unexpected | FileKind::Other => {
                return Err(vec![Problem::new(Location::file(path), Reason::UnexpectedFile)]);
            }
            FileKind::Bad => return Err(vec![Problem::new(Location::file(path), Reason::BadPath)]),
        };
        Ok(Self { bytes, parsed })
    }

    /// The grid of a grid file, read now if it was not yet.
    pub fn grid(&self) -> Option<&Result<Arc<Grid>, GridError>> {
        match &self.parsed {
            Parsed::Grid(grid) => Some(grid.get_or_init(|| Grid::from_file(Arc::clone(&self.bytes)).map(Arc::new))),
            _ => None,
        }
    }

    /// A rough count of the heap bytes its parsed documents hold (not its file's bytes), for the memory estimate.
    pub fn parsed_bytes(&self) -> usize {
        let per = |count: usize, size: usize| count * size;
        match &self.parsed {
            Parsed::Format => 0,
            Parsed::World(_) => size_of::<Located<WorldDoc>>(),
            Parsed::Maps(maps) => {
                per(maps.len(), size_of::<Located<MapDoc>>())
                    + maps
                        .iter()
                        .map(|map| map.doc.flags.len() + map.location.file.as_os_str().len())
                        .sum::<usize>()
            }
            Parsed::Portals(portals) => {
                per(portals.len(), size_of::<Located<PortalDoc>>())
                    + portals
                        .iter()
                        .map(|portal| portal.location.file.as_os_str().len())
                        .sum::<usize>()
            }
            Parsed::Grid(_) => 0,
        }
    }

    /// The grid of a grid file, if a map has used it yet.
    pub fn grid_if_read(&self) -> Option<&Result<Arc<Grid>, GridError>> {
        match &self.parsed {
            Parsed::Grid(grid) => grid.get(),
            _ => None,
        }
    }
}

/// Checks `content.toml`: it parses, and names the format this server reads. Another number is one problem, not a
/// list of field problems (`format.md` §1).
fn read_format(path: &str, bytes: &[u8]) -> Result<(), Vec<Problem>> {
    let text = utf8(path, bytes)?;
    let table: toml::Table = toml::from_str(text).map_err(|error| vec![syntax(path, text, &error)])?;
    let found = table.get("format").and_then(toml::Value::as_integer);
    if found != Some(i64::from(FORMAT)) {
        let reason = Reason::Format { found };
        return Err(vec![Problem::new(Location::file(path).field("format"), reason)]);
    }
    toml::from_str::<FormatDoc>(text).map_err(|error| vec![syntax(path, text, &error)])?;
    Ok(())
}

/// The text of a document.
fn utf8<'b>(path: &str, bytes: &'b [u8]) -> Result<&'b str, Vec<Problem>> {
    core::str::from_utf8(bytes).map_err(|_| {
        vec![Problem::new(
            Location::file(path),
            Reason::Read(io::ErrorKind::InvalidData),
        )]
    })
}

/// A document parsed, or its syntax problem.
fn document<'b, T: DeserializeOwned>(path: &str, bytes: &'b [u8]) -> Result<(&'b str, T), Vec<Problem>> {
    let text = utf8(path, bytes)?;
    let doc = toml::from_str(text).map_err(|error| vec![syntax(path, text, &error)])?;
    Ok((text, doc))
}

/// The syntax problem of a document, at its line.
fn syntax(path: &str, text: &str, error: &toml::de::Error) -> Problem {
    let line = error.span().map(|span| line_of(text, span.start));
    Problem::new(Location::line(path, line), Reason::Syntax(error.message().to_owned()))
}

/// An entry of a document, with the line it starts on.
fn located<T>(path: &str, text: &str, entry: Spanned<T>) -> Located<T> {
    let line = line_of(text, entry.span().start);
    Located {
        location: Location::line(path, Some(line)),
        doc: entry.into_inner(),
    }
}

/// The line, from 1, of a byte offset.
fn line_of(text: &str, offset: usize) -> usize {
    text.as_bytes()
        .get(..offset)
        .map_or(0, |before| before.iter().filter(|&&byte| byte == b'\n').count())
        + 1
}

/// Every file a content version was built from: path → bytes, each with what it was read as.
///
/// Files that are not content (`FileKind::Other`) are never in it. Two versions share every file whose bytes did not
/// change (the same `Arc`), and with it the parsed documents and the grid.
#[derive(Default)]
pub struct Source {
    files: BTreeMap<Arc<str>, Arc<SourceFile>>,
}

impl fmt::Debug for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Source").field("files", &self.files.len()).finish()
    }
}

impl Source {
    pub(crate) const fn from_files(files: BTreeMap<Arc<str>, Arc<SourceFile>>) -> Self {
        Self { files }
    }

    /// The same files, each `Arc` shared.
    pub(crate) fn share(&self) -> Self {
        Self {
            files: self.files.clone(),
        }
    }

    pub(crate) const fn entries(&self) -> &BTreeMap<Arc<str>, Arc<SourceFile>> {
        &self.files
    }

    /// Whether both hold the same paths with the same bytes.
    pub(crate) fn same_files(&self, other: &Self) -> bool {
        self.files.len() == other.files.len()
            && self
                .files
                .iter()
                .zip(&other.files)
                .all(|((path, file), (other_path, other_file))| {
                    path == other_path && same_bytes(&file.bytes, &other_file.bytes)
                })
    }

    /// How many files.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The bytes of a file.
    #[must_use]
    pub fn file(&self, path: &str) -> Option<&Arc<[u8]>> {
        self.files.get(path).map(|file| &file.bytes)
    }

    /// The map documents of the file `path` as this source parsed them, when it holds that file with `bytes`.
    pub(crate) fn parsed_maps(&self, path: &str, bytes: &Arc<[u8]>) -> Option<&[Located<MapDoc>]> {
        match self.files.get(path) {
            Some(file) if same_bytes(&file.bytes, bytes) => match &file.parsed {
                Parsed::Maps(maps) => Some(maps),
                _ => None,
            },
            _ => None,
        }
    }

    /// Every file and its bytes, in path order.
    pub fn files(&self) -> impl Iterator<Item = (&str, &Arc<[u8]>)> {
        self.files.iter().map(|(path, file)| (&**path, &file.bytes))
    }

    /// The bytes of every file together.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.files.values().map(|file| file.bytes.len()).sum()
    }
}

/// Whole files changed, added (path → their bytes) or removed (path → `None`), atomic across kinds.
///
/// A change set comes from a folder ([`crate::read_folder`] gives every file; [`ChangeSet::relative_to`] keeps what
/// differs from a version), from files sent to the server (the development overlay), or from a rollback
/// ([`ChangeSet::between`] two versions' sources). [`crate::prepare`] applies it to a version.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ChangeSet {
    files: BTreeMap<Arc<str>, Option<Arc<[u8]>>>,
}

impl ChangeSet {
    /// No change.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The file at `path` has these bytes (added or changed).
    pub fn write(&mut self, path: impl Into<Arc<str>>, bytes: impl Into<Arc<[u8]>>) -> &mut Self {
        self.files.insert(path.into(), Some(bytes.into()));
        self
    }

    /// The file at `path` is removed.
    pub fn remove(&mut self, path: impl Into<Arc<str>>) -> &mut Self {
        self.files.insert(path.into(), None);
        self
    }

    /// Takes back the change of a path: it does not change any more.
    pub(crate) fn forget(&mut self, path: &str) {
        self.files.remove(path);
    }

    /// Every change, owned.
    pub(crate) fn into_entries(self) -> impl Iterator<Item = (Arc<str>, Option<Arc<[u8]>>)> {
        self.files.into_iter()
    }

    /// The change of a path: its new bytes, `Some(None)` when it is removed, `None` when it does not change.
    #[must_use]
    pub fn get(&self, path: &str) -> Option<Option<&Arc<[u8]>>> {
        self.files.get(path).map(Option::as_ref)
    }

    /// Every change in path order: the new bytes, or `None` for a removal.
    pub fn iter(&self) -> impl Iterator<Item = (&str, Option<&Arc<[u8]>>)> {
        self.files.iter().map(|(path, bytes)| (&**path, bytes.as_ref()))
    }

    /// How many paths change.
    #[must_use]
    pub fn len(&self) -> usize {
        self.files.len()
    }

    /// Whether nothing changes.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.files.is_empty()
    }

    /// The bytes it writes, every file together.
    #[must_use]
    pub fn bytes(&self) -> usize {
        self.files.values().flatten().map(|bytes| bytes.len()).sum()
    }

    /// Lays `over` on top: each of its changes replaces this one's for the same path.
    pub fn layer(&mut self, over: &Self) -> &mut Self {
        for (path, bytes) in &over.files {
            self.files.insert(Arc::clone(path), bytes.clone());
        }
        self
    }

    /// Taking this change set as every file a folder holds (its writes; a removal means the file is not there), what
    /// differs from `source`: the files added or with other bytes, and a removal for every file of `source` not here.
    /// A removal of a path that is not a relative path inside the folder, or of a file of the wrong kind in one of its
    /// folders, is kept, so [`crate::prepare`] refuses it as it refuses such a write.
    #[must_use]
    pub fn relative_to(&self, source: &Source) -> Self {
        let mut changes = Self::new();
        for (path, bytes) in &self.files {
            let keep = match bytes {
                Some(bytes) => source.file(path).is_none_or(|old| !same_bytes(old, bytes)),
                None => matches!(FileKind::of(path), FileKind::Bad | FileKind::Unexpected),
            };
            if keep {
                changes.files.insert(Arc::clone(path), bytes.clone());
            }
        }
        for path in source.files.keys() {
            if self.files.get(path).is_none_or(Option::is_none) {
                changes.files.insert(Arc::clone(path), None);
            }
        }
        changes
    }

    /// What turns the files of `from` into those of `to` (a rollback): `to`'s bytes are shared, not copied.
    #[must_use]
    pub fn between(from: &Source, to: &Source) -> Self {
        let mut changes = Self::new();
        for (path, file) in &to.files {
            if from.file(path).is_none_or(|old| !same_bytes(old, &file.bytes)) {
                changes.files.insert(Arc::clone(path), Some(Arc::clone(&file.bytes)));
            }
        }
        for path in from.files.keys() {
            if !to.files.contains_key(path) {
                changes.files.insert(Arc::clone(path), None);
            }
        }
        changes
    }
}

/// Whether two files have the same bytes.
pub(crate) fn same_bytes(a: &Arc<[u8]>, b: &Arc<[u8]>) -> bool {
    Arc::ptr_eq(a, b) || a == b
}
