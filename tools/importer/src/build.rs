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

use crate::capture;
use crate::gamedata::{self, GENERATED};
use crate::maps::{self, MAP_IDS_FILE, MAPS_FILE};
use content::{ChangeSet, GRID_EXTENSION, GRIDS_FOLDER, Grid, TEXTS_FOLDER};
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

/// The capture in the client's folder.
pub const CAPTURE_FILE: &str = "packet.txt";

/// The overrides of `maps/maps.toml` in the importer's folder.
pub const MAP_OVERRIDES: &str = "maps.toml";

/// Every folder and file of the data folder `importer build` writes, each whole: nothing else is in them. The client's
/// files give the game data's ([`gamedata::OWNED`]), the texts, the grids and the maps; the capture its own
/// ([`capture::OWNED`]).
pub const OWNED: [&str; 14] = concat(
    concat::<7, 3, 10>(gamedata::OWNED, [TEXTS_FOLDER, GRIDS_FOLDER, content::MAPS_FOLDER]),
    capture::OWNED,
);

/// Two lists in one, in order.
const fn concat<const A: usize, const B: usize, const C: usize>(
    first: [&'static str; A],
    second: [&'static str; B],
) -> [&'static str; C] {
    assert!(A + B == C, "the lengths do not add up");
    let mut out = [""; C];
    let mut i = 0;
    while i < A {
        out[i] = first[i];
        i += 1;
    }
    while i < C {
        out[i] = second[i - A];
        i += 1;
    }
    out
}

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
    // The capture and its rules: the maps' music and instances now, the world's rows once the content is known.
    let capture = crate::cli::read_at_most(&client.join(CAPTURE_FILE), capture::MAX_CAPTURE)
        .map(|bytes| capture::parse::read(&String::from_utf8_lossy(&bytes)))
        .map_err(|error| format!("{}: {error}", client.join(CAPTURE_FILE).display()));
    let rules = capture::read_rules(&importer.join(capture::RULES_FOLDER));
    let (capture, rules) = match (capture, rules) {
        (Ok(capture), Ok(rules)) => (capture, rules),
        (capture, rules) => {
            problems.extend(capture.err());
            problems.extend(rules.err());
            return Err(problems);
        }
    };
    let (music, conflicts) = maps::music(&capture.music);
    match (map_ids, overrides) {
        (Ok(map_ids), Ok(overrides)) => {
            let numbers: Vec<u16> = grids.keys().copied().collect();
            let header = format!(
                "{GENERATED}\nEvery map of the client: one per grid of data/client/maps/, its name_id from \
                 data/client/dat/MapIDData.dat,\nits music from the capture's `at`, no flag `base` on an instance \
                 (data/importer/capture/exclude.toml);\nthe rows of data/importer/maps.toml merged over them by id."
            );
            let instance = |map: u16| rules.excluded(map);
            let captured = maps::FromCapture {
                music: &music,
                instance: &instance,
            };
            match maps::maps_document(&header, &numbers, &map_ids, &captured, overrides.as_deref()) {
                Ok(text) => {
                    let count = text.matches("[[map]]").count();
                    let _ = writeln!(
                        built.report,
                        "maps: {count} ({} with the capture's music, {} instances)",
                        numbers.iter().filter(|map| music.contains_key(map)).count(),
                        numbers.iter().filter(|map| rules.excluded(**map)).count()
                    );
                    for conflict in &conflicts {
                        let _ = writeln!(built.report, "  music heard differently: {conflict}");
                    }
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

    if !problems.is_empty() {
        return Err(problems);
    }

    // The content as it will be without the capture's files: the folder's hand-written files with everything generated
    // so far. The capture's rows are checked against it (its maps and grids, monsters, items, skills).
    let hand_written = hand_written(data).map_err(|refused| vec![refused])?;
    let mut files = hand_written.clone();
    for (path, bytes) in &built.files {
        files.write(path.as_str(), bytes.clone());
    }
    let generated = content::load_files(files).map_err(|refused| {
        vec![format!(
            "the content generated from the client's files is refused: {refused}"
        )]
    })?;

    // The portals, placements, shops and recipes of the capture (`docs/spec/content/capture.md`).
    let names = capture::read_names(&client.join(gamedata::LANG_FOLDER)).map_err(|problem| vec![problem])?;
    let captured = capture::build(&capture, &rules, &names, &generated);
    drop(generated);
    let _ = write!(built.report, "{captured}");
    built.files.extend(captured.files);

    // The whole result, as the server will load it: nothing is written (and `--check` does not pass) unless it loads.
    let mut files = hand_written;
    for (path, bytes) in &built.files {
        files.write(path.as_str(), bytes.clone());
    }
    content::load_files(files).map_err(|refused| vec![format!("the generated content is refused: {refused}")])?;
    Ok(built)
}

/// Whether a path of the data folder is one `importer build` writes (under [`OWNED`]).
fn owned(path: &str) -> bool {
    OWNED.iter().any(|owned| {
        path.strip_prefix(owned)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

/// The data folder's files `importer build` does not write (the hand-written content): every file but the client's,
/// the importer's and those under [`OWNED`] (never read, so a stale or stray generated file is `--check`'s to report
/// and the build's to remove, not a refusal), hidden ones skipped. Which of them are content is the loader's to say.
fn hand_written(data: &Path) -> Result<ChangeSet, String> {
    fn walk(data: &Path, relative: &str, files: &mut ChangeSet) -> Result<(), String> {
        let folder = data.join(relative);
        let entries = fs::read_dir(&folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        let mut found = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|error| format!("{}: {error}", folder.display()))?;
            let name = entry.file_name().to_string_lossy().into_owned();
            if name.starts_with('.') {
                continue;
            }
            let path = if relative.is_empty() {
                name
            } else {
                format!("{relative}/{name}")
            };
            let skipped = relative.is_empty() && (path == CLIENT_FOLDER || path == IMPORTER_FOLDER);
            if skipped || owned(&path) {
                continue;
            }
            let kind = entry
                .file_type()
                .map_err(|error| format!("{}: {error}", entry.path().display()))?;
            found.push((path, kind.is_dir()));
        }
        found.sort();
        for (path, is_dir) in found {
            if is_dir {
                walk(data, &path, files)?;
            } else {
                let full = data.join(&path);
                let bytes = crate::cli::read_at_most(&full, crate::cli::MAX_ARCHIVE)
                    .map_err(|error| format!("{}: {error}", full.display()))?;
                files.write(path.as_str(), bytes);
            }
        }
        Ok(())
    }
    let mut files = ChangeSet::new();
    walk(data, "", &mut files)?;
    Ok(files)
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
