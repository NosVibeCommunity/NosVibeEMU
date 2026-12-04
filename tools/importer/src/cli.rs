//! The command line: `importer <command> <arguments>`.

use crate::gamedata;
use crate::maps::{self, grid_path};
use crate::portals::{self, SourceFile};
use crate::upgrades;
use content::{Grid, PORTALS_FOLDER, TEXTS_FOLDER};
use std::collections::BTreeMap;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The help text.
pub const USAGE: &str = "\
usage: importer <command> <arguments>

commands:
  game-data <NostaleData-dir> <content-dir>
      Imports the client's items, buff cards, skills, monsters, BCard templates and the texts of every
      language (NSgtdData.NOS, NSlangData_<LANG>.NOS, NScliData_<LANG>.NOS) into <content-dir>: items/,
      cards/, skills/, monsters/, texts/ and bcards.toml are replaced whole. Nothing is written if any
      row is refused. Prints what was imported and what was kept in `unknown`.
  upgrades <reference-systems-dir> <content-dir>
      Converts the reference server's shell, carved rune, cellon and tattoo configuration (its systems/
      folder) into <content-dir>/upgrades/: shells.toml, runes.toml, cellons.toml, tattoos.toml (decision
      D69: run once; the files are ours from then on). The tattoo designs' cast numbers come from the
      content's skills. Nothing is written if any file is refused.
  maps <NStcData.NOS> <content-dir>
      Writes the grid of every map in the client's NStcData.NOS to <content-dir>/grids/<map>.bin.
      Entries that are not grids are skipped and listed.
  portals <map_portals-dir> <content-dir>
      Converts the reference server's portal files (every .yaml and .yml file under <map_portals-dir>)
      to <content-dir>/portals/imported.toml. Nothing is written if any file is refused.
  grid-from-text <drawing.txt> <grid.bin>
      Writes the grid of a drawing ('.' walkable, '#' blocked; one line per row).
  check <content-dir>
      Loads and validates a content directory and lists every problem.
  diff <old-content-dir> <new-content-dir>
      Prints what changed from the first content directory to the second: the files, then each part's added,
      removed and changed IDs and the maps they touch (a content pull request's description).
  help
      Prints this text.";

/// The largest client archive `importer maps` reads (the client's own is a few MiB): a larger file is refused before
/// it is read into memory.
pub const MAX_ARCHIVE: u64 = 256 << 20;

/// The largest text file (portal file, drawing) the importer reads.
pub const MAX_TEXT: u64 = 16 << 20;

/// Reads a whole file of at most `limit` bytes; a larger one is refused (`InvalidData`) after reading `limit + 1` bytes,
/// so its size never decides what is allocated.
///
/// # Errors
/// The file's I/O error, or `InvalidData` when it holds more than `limit` bytes.
pub fn read_at_most(path: &Path, limit: u64) -> io::Result<Vec<u8>> {
    let file = fs::File::open(path)?;
    let mut bytes = Vec::new();
    file.take(limit.saturating_add(1)).read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            format!("larger than {limit} bytes"),
        ));
    }
    Ok(bytes)
}

fn read_text(path: &Path) -> io::Result<String> {
    String::from_utf8(read_at_most(path, MAX_TEXT)?)
        .map_err(|_| io::Error::new(io::ErrorKind::InvalidData, "stream did not contain valid UTF-8"))
}

/// The file `importer portals` writes, in the portal folder.
pub const IMPORTED_PORTALS: &str = "imported.toml";

/// Runs a command line (without the program name); the exit code is 0 on success, 1 on a failure, 2 on a usage
/// error.
pub fn run(args: &[OsString]) -> ExitCode {
    let args: Vec<&Path> = args.iter().map(Path::new).collect();
    let command = args.first().and_then(|command| command.to_str());
    let result = match (command, args.get(1..).unwrap_or_default()) {
        (Some("game-data"), [client, content]) => import_game_data(client, content),
        (Some("upgrades"), [systems, content]) => import_upgrades(systems, content),
        (Some("maps"), [archive, content]) => import_maps(archive, content),
        (Some("portals"), [folder, content]) => import_portals(folder, content),
        (Some("grid-from-text"), [drawing, grid]) => grid_from_text(drawing, grid),
        (Some("check"), [content]) => check(content),
        (Some("diff"), [old, new]) => diff(old, new).map(|text| println!("{text}")),
        (Some("help" | "--help" | "-h"), []) => {
            println!("{USAGE}");
            Ok(())
        }
        _ => {
            eprintln!("{USAGE}");
            return ExitCode::from(2);
        }
    };
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("importer: {message}");
            ExitCode::FAILURE
        }
    }
}

fn import_maps(archive: &Path, content: &Path) -> Result<(), String> {
    let bytes = read_at_most(archive, MAX_ARCHIVE).map_err(|error| format!("{}: {error}", archive.display()))?;
    let folder = grid_path(content, 0);
    if let Some(folder) = folder.parent() {
        fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
    }
    // Each grid is written as it is unpacked: the archive's grids are never all in memory at once.
    let found = maps::import(&bytes, |map, grid| {
        let path = grid_path(content, map);
        fs::write(&path, grid).map_err(|error| format!("{}: {error}", path.display()))
    })
    .map_err(|error| match error {
        maps::ImportError::Write(message) => message,
        other => format!("{}: {other}", archive.display()),
    })?;
    for (id, skip) in &found.skipped {
        eprintln!("skipped entry {id}: {skip}");
    }
    println!(
        "{} grids written to {}, {} entries skipped",
        found.written,
        content.display(),
        found.skipped.len()
    );
    Ok(())
}

/// The client's `NostaleData` folder: files found by name without ASCII case.
struct ClientFolder<'a>(&'a Path);

impl gamedata::Files for ClientFolder<'_> {
    fn read(&self, name: &str) -> Result<Option<Vec<u8>>, String> {
        let entries = fs::read_dir(self.0).map_err(|error| format!("{}: {error}", self.0.display()))?;
        for entry in entries {
            let entry = entry.map_err(|error| format!("{}: {error}", self.0.display()))?;
            if entry.file_name().to_string_lossy().eq_ignore_ascii_case(name) {
                let path = entry.path();
                return read_at_most(&path, MAX_ARCHIVE)
                    .map(Some)
                    .map_err(|error| format!("{}: {error}", path.display()));
            }
        }
        Ok(None)
    }
}

fn import_game_data(client: &Path, content: &Path) -> Result<(), String> {
    let imported = gamedata::import(&ClientFolder(client)).map_err(|problems| {
        let mut message = format!("{} problems, nothing written:", problems.len());
        for problem in &problems {
            message.push_str("\n  ");
            message.push_str(problem);
        }
        message
    })?;
    let staging = content.join(STAGING);
    let staged = stage(content, &staging, &imported.files).and_then(|()| {
        content::load(&staging)
            .map_err(|refused| format!("the imported content is refused, nothing replaced: {refused}"))
    });
    let result = staged.and_then(|_| replace(content, &staging, &imported.files));
    let _ = fs::remove_dir_all(&staging);
    result?;
    print!("{}", imported.report);
    println!("{} files written to {}", imported.files.len(), content.display());
    Ok(())
}

/// The folder a re-import is assembled and checked in before it replaces anything: inside the content folder (one
/// file system, so the replacement is a rename), hidden (a load never reads it), removed afterwards.
const STAGING: &str = ".import-staging";

/// Assembles the imported content in `staging`: every file of `content` the import does not own, linked (a hard
/// link, or a copy where links are refused), then the imported files written over them. A failure leaves `content`
/// as it was.
fn stage(content: &Path, staging: &Path, files: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    let _ = fs::remove_dir_all(staging);
    fs::create_dir_all(staging).map_err(|error| format!("{}: {error}", staging.display()))?;
    link_retained(content, staging, Path::new("")).map_err(|error| format!("{}: {error}", staging.display()))?;
    for (relative, bytes) in files {
        let path = staging.join(relative);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        }
        // A retained text is a link to the destination's file: unlink it first, so the write is the staging's own.
        if path.exists() {
            fs::remove_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        }
        fs::write(&path, bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(())
}

/// Links every file under `top/relative` into `staging`, but the folders and files the import owns, hidden entries
/// (the repository's `.git`, the staging folder) and nothing else.
fn link_retained(top: &Path, staging: &Path, relative: &Path) -> io::Result<()> {
    for entry in fs::read_dir(top.join(relative))? {
        let entry = entry?;
        let name = entry.file_name();
        if name.as_encoded_bytes().starts_with(b".") {
            continue;
        }
        let path = relative.join(&name);
        let shown = path.to_string_lossy().replace('\\', "/");
        if gamedata::OWNED.contains(&shown.as_str()) {
            continue;
        }
        if entry.file_type()?.is_dir() {
            fs::create_dir_all(staging.join(&path))?;
            link_retained(top, staging, &path)?;
        } else if fs::hard_link(top.join(&path), staging.join(&path)).is_err() {
            fs::copy(top.join(&path), staging.join(&path))?;
        }
    }
    Ok(())
}

/// Replaces the owned folders and files of `content` with the staged ones (each a rename), and writes the imported
/// text files over the content's (the others stay).
fn replace(content: &Path, staging: &Path, files: &BTreeMap<String, Vec<u8>>) -> Result<(), String> {
    let old = staging.join(".replaced");
    fs::create_dir_all(&old).map_err(|error| format!("{}: {error}", old.display()))?;
    for owned in gamedata::OWNED {
        let (target, staged) = (content.join(owned), staging.join(owned));
        if target.exists() {
            fs::rename(&target, old.join(owned)).map_err(|error| format!("{}: {error}", target.display()))?;
        }
        if staged.exists() {
            fs::rename(&staged, &target).map_err(|error| format!("{}: {error}", target.display()))?;
        }
    }
    for relative in files.keys().filter(|path| path.starts_with(TEXTS_FOLDER)) {
        let (target, staged) = (content.join(relative), staging.join(relative));
        if let Some(folder) = target.parent() {
            fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        }
        fs::rename(&staged, &target).map_err(|error| format!("{}: {error}", target.display()))?;
    }
    Ok(())
}

/// The reference server's configuration folder.
struct ReferenceFolder<'a>(&'a Path);

impl upgrades::Files for ReferenceFolder<'_> {
    fn read(&self, relative: &str) -> Result<String, String> {
        let path = self.0.join(relative);
        read_text(&path).map_err(|error| format!("{}: {error}", path.display()))
    }
}

fn import_upgrades(systems: &Path, content: &Path) -> Result<(), String> {
    let loaded = content::load(content).map_err(|refused| format!("{}: {refused}", content.display()))?;
    let casts: upgrades::CastIds = loaded
        .skills()
        .iter()
        .map(|skill| (skill.id.get(), skill.cast_id))
        .collect();
    let converted = upgrades::convert(&ReferenceFolder(systems), &casts).map_err(|problems| {
        let mut message = format!("{} problems, nothing written:", problems.len());
        for problem in &problems {
            message.push_str("\n  ");
            message.push_str(problem);
        }
        message
    })?;
    for (relative, bytes) in &converted.files {
        let path = content.join(relative);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        }
        fs::write(&path, bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    for note in &converted.notes {
        println!("{note}");
    }
    println!("{} files written to {}", converted.files.len(), content.display());
    Ok(())
}

fn import_portals(folder: &Path, content: &Path) -> Result<(), String> {
    let mut files = Vec::new();
    yaml_files(folder, Path::new(""), &mut files).map_err(|error| format!("{}: {error}", folder.display()))?;
    let count = files.len();
    let converted = portals::convert(files).map_err(|errors| {
        let mut message = format!("{} problems, nothing written:", errors.len());
        for error in &errors {
            message.push_str("\n  ");
            message.push_str(&error.to_string());
        }
        message
    })?;
    let out_folder = content.join(PORTALS_FOLDER);
    fs::create_dir_all(&out_folder).map_err(|error| format!("{}: {error}", out_folder.display()))?;
    let out = out_folder.join(IMPORTED_PORTALS);
    fs::write(&out, portals::to_toml(&converted)).map_err(|error| format!("{}: {error}", out.display()))?;
    for dropped in &converted.dropped {
        eprintln!(
            "{}:{}: {} dropped (portal documents have no such field)",
            dropped.file, dropped.line, dropped.key
        );
    }
    println!(
        "{} portals from {count} files written to {}",
        converted.portals.len(),
        out.display()
    );
    Ok(())
}

/// Every `.yaml` and `.yml` file under `folder`, recursively, with its path relative to the top folder.
fn yaml_files(top: &Path, relative: &Path, out: &mut Vec<SourceFile>) -> io::Result<()> {
    for entry in fs::read_dir(top.join(relative))? {
        let entry = entry?;
        let path: PathBuf = relative.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            yaml_files(top, &path, out)?;
        } else if path
            .extension()
            .is_some_and(|extension| extension == "yaml" || extension == "yml")
        {
            let text = read_text(&top.join(&path))?;
            let shown = path
                .components()
                .map(|part| part.as_os_str().to_string_lossy())
                .collect::<Vec<_>>();
            out.push(SourceFile {
                path: shown.join("/"),
                text,
            });
        }
    }
    Ok(())
}

fn grid_from_text(drawing: &Path, grid: &Path) -> Result<(), String> {
    let text = read_text(drawing).map_err(|error| format!("{}: {error}", drawing.display()))?;
    let parsed = Grid::from_text(&text).map_err(|error| format!("{}: {error}", drawing.display()))?;
    fs::write(grid, parsed.to_bytes()).map_err(|error| format!("{}: {error}", grid.display()))?;
    println!(
        "{} by {} cells written to {}",
        parsed.width(),
        parsed.height(),
        grid.display()
    );
    Ok(())
}

fn check(content: &Path) -> Result<(), String> {
    let loaded = content::load(content).map_err(|refused| refused.to_string())?;
    println!("{}", report(content, &loaded));
    Ok(())
}

/// What `importer check` prints of a loaded folder: its counts, the coverage report (per server id its uses and its
/// verification), the texts' report and the gaps (`docs/spec/content/format.md` §6).
#[must_use]
pub fn report(folder: &Path, loaded: &content::Content) -> String {
    format!(
        "{}: {} maps, {} portals, {} bytes of grids\n{}\n{}\n{}\n{}",
        folder.display(),
        loaded.maps().len(),
        loaded.portals().len(),
        loaded.grid_bytes(),
        content::status::Counts(loaded),
        content::status::CoverageText(loaded),
        content::status::TextsText(loaded),
        content::status::GapsText(loaded),
    )
}

/// The most paths a file list shows; the rest are counted.
const SHOWN_PATHS: usize = 20;

/// What changed from the content under `old` to the content under `new`, as `importer diff` prints it: the files
/// written and removed, then the diff per part (`content::Diff`). The second folder is prepared against the first, as
/// a reload would.
///
/// # Errors
/// A message when either folder is refused (with every problem) or cannot be read.
pub fn diff(old: &Path, new: &Path) -> Result<String, String> {
    let before = content::load(old).map_err(|refused| format!("{}: {refused}", old.display()))?;
    let files = content::read_folder(new).map_err(|refused| format!("{}: {refused}", new.display()))?;
    let prepared = content::prepare(&before, files.relative_to(before.source()))
        .map_err(|refused| format!("{}: {refused}", new.display()))?;
    let (written, removed): (Vec<_>, Vec<_>) = prepared.changes().iter().partition(|(_, bytes)| bytes.is_some());
    let list = |paths: &[(&str, Option<&std::sync::Arc<[u8]>>)]| {
        if paths.is_empty() {
            return "none".to_owned();
        }
        let mut text = paths
            .iter()
            .take(SHOWN_PATHS)
            .map(|(path, _)| *path)
            .collect::<Vec<_>>()
            .join(", ");
        if paths.len() > SHOWN_PATHS {
            text.push_str(&format!(" and {} more", paths.len() - SHOWN_PATHS));
        }
        text
    };
    Ok(format!(
        "{} -> {}\nfiles written: {}\nfiles removed: {}\n{}",
        old.display(),
        new.display(),
        list(&written),
        list(&removed),
        prepared.diff()
    ))
}
