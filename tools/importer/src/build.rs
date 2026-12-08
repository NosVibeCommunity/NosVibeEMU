//! `importer build`: every generated file of the game data folder (`data/`) from the client's files (`data/client/`)
//! and the importer's hand-written inputs (`data/importer/`), in one go (`docs/spec/content/import.md` §0).
//!
//! ```text
//! data/client/     the client's files, unpacked, never edited: dat/, lang/, maps/, packet.txt
//! data/importer/   the importer's hand-written inputs: overrides merged over generated rows, exclude lists
//! data/            the content the server loads: the generated files (OWNED) and the hand-written ones
//! ```
//!
//! The same inputs give the same bytes on every run. `--check` writes nothing and lists every generated file that
//! differs from, is missing in or is extra in the folder.

use crate::gamedata::{self, GENERATED};
use crate::maps::{self, MAP_IDS_FILE, MAPS_FILE};
use content::{GRID_EXTENSION, GRIDS_FOLDER, Grid, TEXTS_FOLDER};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::Path;

/// The client's files in the data folder.
pub const CLIENT_FOLDER: &str = "client";

/// The importer's hand-written inputs in the data folder.
pub const IMPORTER_FOLDER: &str = "importer";

/// The client's grids in its folder: one file per map, named by its number.
pub const CLIENT_MAPS_FOLDER: &str = "maps";

/// The overrides of `maps/maps.toml` in the importer's folder.
pub const MAP_OVERRIDES: &str = "maps.toml";

/// The files of the capture (`data/client/packet.txt`): portals, monster and NPC placements, shops, recipes.
pub const CAPTURE_OWNED: [&str; 4] = [
    content::PORTALS_FOLDER,
    content::SPAWNS_FOLDER,
    content::SHOPS_FOLDER,
    content::RECIPES_FILE,
];

/// Every folder and file of the data folder `importer build` writes, each whole: nothing else is in them.
pub const OWNED: [&str; 14] = [
    content::ITEMS_FOLDER,
    content::CARDS_FOLDER,
    content::SKILLS_FOLDER,
    content::MONSTERS_FOLDER,
    content::MONSTER_DROPS_FOLDER,
    content::TEMPLATES_FILE,
    content::DIALOGS_FILE,
    TEXTS_FOLDER,
    GRIDS_FOLDER,
    content::MAPS_FOLDER,
    CAPTURE_OWNED[0],
    CAPTURE_OWNED[1],
    CAPTURE_OWNED[2],
    CAPTURE_OWNED[3],
];

/// What a build made: every generated file (path in the data folder, bytes) and its report.
#[derive(Debug, Default)]
pub struct Built {
    /// The files, by path.
    pub files: BTreeMap<String, Vec<u8>>,
    /// What was generated.
    pub report: String,
}

/// How a generated file differs from the data folder's.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Difference {
    /// The folder's bytes differ.
    Differs,
    /// The folder lacks it.
    Missing,
    /// The folder has it in a generated folder, and the build does not.
    Extra,
}

impl Difference {
    /// The word `--check` prints.
    #[must_use]
    pub const fn word(self) -> &'static str {
        match self {
            Self::Differs => "differs",
            Self::Missing => "missing",
            Self::Extra => "extra",
        }
    }
}

/// The client's files in a folder (`data/client/`), read by path.
pub struct ClientFolder<'a>(pub &'a Path);

impl gamedata::Files for ClientFolder<'_> {
    fn read(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let path = self.0.join(name);
        match crate::cli::read_at_most(&path, crate::cli::MAX_ARCHIVE) {
            Ok(bytes) => Ok(Some(bytes)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(error) => Err(format!("{}: {error}", path.display())),
        }
    }
}

/// Generates every file of [`OWNED`] for the data folder `data` (its `client/` and `importer/` folders), in memory.
///
/// # Errors
///
/// Every problem found (a client file that is missing or cannot be read, a row the importer refuses, an override
/// that is not one): nothing is generated then.
pub fn generate(data: &Path) -> Result<Built, Vec<String>> {
    let client = data.join(CLIENT_FOLDER);
    let importer = data.join(IMPORTER_FOLDER);
    let mut problems = Vec::new();
    let mut built = Built::default();

    // The items, cards, skills, monsters, their drop lists, the BCard templates, the dialogs and the texts.
    match gamedata::import(&ClientFolder(&client)) {
        Ok(imported) => {
            if !imported.report.missing.is_empty() {
                problems.extend(
                    imported
                        .report
                        .missing
                        .iter()
                        .map(|path| format!("{CLIENT_FOLDER}/{path}: missing")),
                );
            }
            let _ = write!(built.report, "{}", imported.report);
            built.files.extend(imported.files);
        }
        Err(found) => problems.extend(found),
    }

    // The grids: every grid of the client, as it is.
    let grids = match client_grids(&client.join(CLIENT_MAPS_FOLDER)) {
        Ok((grids, skipped)) => {
            for (name, why) in &skipped {
                let _ = writeln!(
                    built.report,
                    "{CLIENT_FOLDER}/{CLIENT_MAPS_FOLDER}/{name} skipped: {why}"
                );
            }
            let _ = writeln!(built.report, "grids: {}", grids.len());
            grids
        }
        Err(error) => {
            problems.push(error);
            BTreeMap::new()
        }
    };

    // The maps: one per grid, named from MapIDData.dat, with the overrides merged.
    let map_ids = ClientFolder(&client)
        .read_required(&format!("{}/{MAP_IDS_FILE}", gamedata::DAT_FOLDER))
        .map(|bytes| {
            let rows: String = gamedata::texts::rows(&bytes)
                .iter()
                .map(|&byte| char::from(byte))
                .collect();
            maps::map_id_rows(&rows)
        });
    let overrides = read_optional(&importer.join(MAP_OVERRIDES));
    match (map_ids, overrides) {
        (Ok(map_ids), Ok(overrides)) => {
            let numbers: Vec<u16> = grids.keys().copied().collect();
            let header = format!(
                "{GENERATED}\nEvery map of the client: one per grid of data/client/maps/, its name_id from \
                 data/client/dat/MapIDData.dat;\nthe rows of data/importer/maps.toml merged over them by id."
            );
            match maps::maps_document(&header, &numbers, &map_ids, overrides.as_deref()) {
                Ok(text) => {
                    let count = text.matches("[[map]]").count();
                    let _ = writeln!(built.report, "maps: {count}");
                    built.files.insert(MAPS_FILE.to_owned(), text.into_bytes());
                }
                Err(found) => problems.extend(
                    found
                        .into_iter()
                        .map(|problem| format!("{IMPORTER_FOLDER}/{MAP_OVERRIDES}: {problem}")),
                ),
            }
        }
        (map_ids, overrides) => {
            problems.extend(map_ids.err());
            problems.extend(overrides.err());
        }
    }
    for (map, bytes) in grids {
        built
            .files
            .insert(format!("{GRIDS_FOLDER}/{map}.{GRID_EXTENSION}"), bytes);
    }

    // capture: portals/, spawns/, shops/, recipes.toml (from data/client/packet.txt). Until the capture is read, the
    // data folder's own files are carried over as they are.
    match carried_over(data, &CAPTURE_OWNED) {
        Ok(files) => {
            let _ = writeln!(built.report, "capture files carried over: {}", files.len());
            built.files.extend(files);
        }
        Err(error) => problems.push(error),
    }

    if problems.is_empty() { Ok(built) } else { Err(problems) }
}

impl ClientFolder<'_> {
    fn read_required(&self, name: &str) -> Result<Vec<u8>, String> {
        use gamedata::Files as _;
        self.read(name)?
            .ok_or_else(|| format!("{CLIENT_FOLDER}/{name}: missing"))
    }
}

/// A file's text, or `None` when it is absent.
fn read_optional(path: &Path) -> Result<Option<String>, String> {
    match fs::read_to_string(path) {
        Ok(text) => Ok(Some(text)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(error) => Err(format!("{}: {error}", path.display())),
    }
}

/// Grid files by map number.
type Grids = BTreeMap<u16, Vec<u8>>;

/// The client's grids (`data/client/maps/<n>`) by map number, and the files skipped (a name that is no map number, a
/// file that is no grid) with why.
fn client_grids(folder: &Path) -> Result<(Grids, Vec<(String, String)>), String> {
    let entries = fs::read_dir(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    let mut grids = BTreeMap::new();
    let mut skipped = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|error| format!("{}: {error}", folder.display()))?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if name.starts_with('.') {
            continue;
        }
        let canonical = name.bytes().all(|byte| byte.is_ascii_digit()) && (name == "0" || !name.starts_with('0'));
        let Some(map) = canonical.then(|| name.parse::<u16>().ok()).flatten() else {
            skipped.push((name, "not a map number (0 to 65535)".to_owned()));
            continue;
        };
        let path = entry.path();
        let bytes = crate::cli::read_at_most(&path, crate::cli::MAX_ARCHIVE)
            .map_err(|error| format!("{}: {error}", path.display()))?;
        match Grid::parse(&bytes) {
            Ok(_) => {
                grids.insert(map, bytes);
            }
            Err(error) => skipped.push((name, error.to_string())),
        }
    }
    skipped.sort();
    Ok((grids, skipped))
}

/// The files of `owned` (folders and files of the data folder) as they are.
fn carried_over(data: &Path, owned: &[&str]) -> Result<BTreeMap<String, Vec<u8>>, String> {
    let mut files = BTreeMap::new();
    for path in owned {
        for relative in present(data, path).map_err(|error| format!("{}: {error}", data.join(path).display()))? {
            let full = data.join(&relative);
            let bytes = fs::read(&full).map_err(|error| format!("{}: {error}", full.display()))?;
            files.insert(relative, bytes);
        }
    }
    Ok(files)
}

/// The files at `path` in the data folder: the file itself, or every file under the folder (hidden ones skipped), by
/// path with `/`, in order. Nothing when it is absent.
fn present(data: &Path, path: &str) -> io::Result<Vec<String>> {
    fn walk(data: &Path, relative: &str, out: &mut Vec<String>) -> io::Result<()> {
        for entry in fs::read_dir(data.join(relative))? {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = format!("{relative}/{name}");
            if entry.file_type()?.is_dir() {
                walk(data, &path, out)?;
            } else {
                out.push(path);
            }
        }
        Ok(())
    }
    let mut out = Vec::new();
    match fs::metadata(data.join(path)) {
        Ok(meta) if meta.is_dir() => walk(data, path, &mut out)?,
        Ok(_) => out.push(path.to_owned()),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {}
        Err(error) => return Err(error),
    }
    out.sort();
    Ok(out)
}

/// Every generated file that differs from the data folder's, is missing there, or is there in a generated folder
/// without being generated, by path.
///
/// # Errors
///
/// A message when the data folder cannot be read.
pub fn differences(built: &Built, data: &Path) -> Result<Vec<(String, Difference)>, String> {
    let mut found = Vec::new();
    for path in OWNED {
        let on_disk = present(data, path).map_err(|error| format!("{}: {error}", data.join(path).display()))?;
        for relative in on_disk {
            if !built.files.contains_key(&relative) {
                found.push((relative, Difference::Extra));
            }
        }
    }
    for (relative, bytes) in &built.files {
        let full = data.join(relative);
        match fs::read(&full) {
            Ok(on_disk) if on_disk == *bytes => {}
            Ok(_) => found.push((relative.clone(), Difference::Differs)),
            Err(error) if error.kind() == io::ErrorKind::NotFound => {
                found.push((relative.clone(), Difference::Missing));
            }
            Err(error) => return Err(format!("{}: {error}", full.display())),
        }
    }
    found.sort();
    Ok(found)
}
