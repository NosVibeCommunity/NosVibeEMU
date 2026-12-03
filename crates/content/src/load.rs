//! Loading a content directory (`docs/spec/content/format.md`, "Layout").
//!
//! ```text
//! <root>/world.toml        the world settings
//! <root>/maps/*.toml       map documents, any number of [[map]] per file
//! <root>/portals/*.toml    portal documents, any number of [[portal]] per file
//! <root>/grids/<n>.bin     the grid of client map n, as the client stores it
//! ```
//!
//! Other entries of the root are not read. Files are read in name order, so the problems of a refused directory come
//! in the same order on every machine.

use crate::assemble::{GridSlot, Located, Sources, WorldSlot, assemble};
use crate::grid::Grid;
use crate::kinds::map::MapDoc;
use crate::kinds::portal::PortalDoc;
use crate::kinds::world::WorldDoc;
use crate::problem::{Location, Problem, Reason, Refused};
use crate::version::{Content, ContentVersion};
use ids::MapId;
use serde::Deserialize;
use serde::de::DeserializeOwned;
use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use toml::Spanned;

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

/// A file of map documents.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct MapFile {
    #[serde(default)]
    map: Vec<Spanned<MapDoc>>,
}

/// A file of portal documents.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct PortalFile {
    #[serde(default)]
    portal: Vec<Spanned<PortalDoc>>,
}

/// Loads and checks the content under `root` as [`ContentVersion::FIRST`].
///
/// # Errors
///
/// [`Refused`] with every problem found: unreadable files, documents that do not parse, and everything validation
/// refuses.
pub fn load(root: &Path) -> Result<Content, Refused> {
    load_version(root, ContentVersion::FIRST)
}

/// Loads and checks the content under `root` as `version`.
///
/// # Errors
///
/// As [`load`].
pub fn load_version(root: &Path, version: ContentVersion) -> Result<Content, Refused> {
    let mut sources = Sources {
        root: Some(Location::file(WORLD_FILE)),
        ..Sources::default()
    };
    if let Err(error) = fs::read_dir(root) {
        let problem = Problem::new(Location::file(root), Reason::Read(error.kind()));
        return Err(Refused::new(vec![problem]));
    }
    let problems = &mut sources.problems;
    sources.world = read_world(root, problems);
    for (file, text) in documents(root, MAPS_FOLDER, problems) {
        if let Some(doc) = parse::<MapFile>(&file, &text, problems) {
            sources
                .maps
                .extend(doc.map.into_iter().map(|map| located(&file, &text, map)));
        }
    }
    for (file, text) in documents(root, PORTALS_FOLDER, problems) {
        if let Some(doc) = parse::<PortalFile>(&file, &text, problems) {
            sources
                .portals
                .extend(doc.portal.into_iter().map(|portal| located(&file, &text, portal)));
        }
    }
    let files = grid_files(root, problems);
    let wanted: Vec<MapId> = sources.client_maps().map(|(client_map, _)| client_map).collect();
    for client_map in wanted {
        if sources.grids.contains_key(&client_map) {
            continue;
        }
        let Some(file) = files.get(&client_map) else { continue };
        let slot = match fs::read(root.join(file)) {
            Ok(bytes) => match Grid::parse(&bytes) {
                Ok(grid) => GridSlot::Ready(Arc::new(grid)),
                Err(error) => {
                    sources
                        .problems
                        .push(Problem::new(Location::file(file), Reason::Grid(error)));
                    GridSlot::Refused
                }
            },
            Err(error) => {
                sources
                    .problems
                    .push(Problem::new(Location::file(file), Reason::Read(error.kind())));
                GridSlot::Refused
            }
        };
        sources.grids.insert(client_map, slot);
    }
    assemble(sources, version)
}

/// The world document: missing (the assembly reports that), refused (its problem is listed here, once), or read.
fn read_world(root: &Path, problems: &mut Vec<Problem>) -> WorldSlot {
    let text = match fs::read_to_string(root.join(WORLD_FILE)) {
        Ok(text) => text,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return WorldSlot::Missing,
        Err(error) => {
            problems.push(Problem::new(Location::file(WORLD_FILE), Reason::Read(error.kind())));
            return WorldSlot::Refused;
        }
    };
    match parse::<WorldDoc>(Path::new(WORLD_FILE), &text, problems) {
        Some(doc) => WorldSlot::Ready(Located {
            location: Location::file(WORLD_FILE),
            doc,
        }),
        None => WorldSlot::Refused,
    }
}

/// The `.toml` files of a folder, by name, with their text (paths relative to the root). A missing folder has none.
fn documents(root: &Path, folder: &str, problems: &mut Vec<Problem>) -> Vec<(PathBuf, String)> {
    let mut found = Vec::new();
    for file in folder_files(root, folder, problems) {
        if file.extension().is_none_or(|extension| extension != "toml") {
            problems.push(Problem::new(Location::file(file), Reason::UnexpectedFile));
            continue;
        }
        match fs::read_to_string(root.join(&file)) {
            Ok(text) => found.push((file, text)),
            Err(error) => problems.push(Problem::new(Location::file(file), Reason::Read(error.kind()))),
        }
    }
    found
}

/// The grid files, by client map. Only the grids a map uses are read afterwards.
fn grid_files(root: &Path, problems: &mut Vec<Problem>) -> BTreeMap<MapId, PathBuf> {
    let mut files = BTreeMap::new();
    for file in folder_files(root, GRIDS_FOLDER, problems) {
        match grid_number(&file) {
            Some(client_map) => {
                files.insert(client_map, file);
            }
            None => problems.push(Problem::new(Location::file(file), Reason::UnexpectedFile)),
        }
    }
    files
}

/// The client map a grid file is named for: `<n>.bin`, `n` a map number written without leading zeros.
fn grid_number(file: &Path) -> Option<MapId> {
    if file.extension()? != GRID_EXTENSION {
        return None;
    }
    let stem = file.file_stem()?.to_str()?;
    let canonical = stem.bytes().all(|byte| byte.is_ascii_digit()) && (stem == "0" || !stem.starts_with('0'));
    canonical.then(|| stem.parse().ok().map(MapId::new)).flatten()
}

/// The entries of a folder of the root, by name, as paths relative to the root; hidden entries (a name starting with
/// `.`) are skipped. A subfolder is an unexpected file.
fn folder_files(root: &Path, folder: &str, problems: &mut Vec<Problem>) -> Vec<PathBuf> {
    let entries = match fs::read_dir(root.join(folder)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            problems.push(Problem::new(Location::file(folder), Reason::Read(error.kind())));
            return Vec::new();
        }
    };
    let mut files = Vec::new();
    for entry in entries {
        let entry = match entry {
            Ok(entry) => entry,
            Err(error) => {
                problems.push(Problem::new(Location::file(folder), Reason::Read(error.kind())));
                continue;
            }
        };
        let name = entry.file_name();
        if name.as_encoded_bytes().starts_with(b".") {
            continue;
        }
        let file = Path::new(folder).join(&name);
        match entry.file_type() {
            Ok(kind) if kind.is_file() => files.push(file),
            Ok(_) => problems.push(Problem::new(Location::file(file), Reason::UnexpectedFile)),
            Err(error) => problems.push(Problem::new(Location::file(file), Reason::Read(error.kind()))),
        }
    }
    files.sort();
    files
}

/// A document parsed, or its syntax problem listed.
fn parse<T: DeserializeOwned>(file: &Path, text: &str, problems: &mut Vec<Problem>) -> Option<T> {
    toml::from_str(text)
        .map_err(|error| {
            let line = error.span().map(|span| line_of(text, span.start));
            problems.push(Problem::new(
                Location::line(file, line),
                Reason::Syntax(error.message().to_owned()),
            ));
        })
        .ok()
}

/// An entry of a document, with the line it starts on.
fn located<T>(file: &Path, text: &str, entry: Spanned<T>) -> Located<T> {
    let line = line_of(text, entry.span().start);
    Located {
        location: Location::line(file, Some(line)),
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
