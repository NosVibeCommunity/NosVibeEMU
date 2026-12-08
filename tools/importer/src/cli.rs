//! The command line: `importer <command> <arguments>`.

use crate::build;
use crate::gamedata;
use crate::publish;
use content::Grid;
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The help text.
pub const USAGE: &str = "\
usage: importer <command> <arguments>

commands:
  build [--check] [<data-dir>]
      Regenerates every generated file of the game data folder (default data/, from the repository's root) from
      the client's files (<data-dir>/client/: dat/, lang/, maps/, packet.txt) and the importer's hand-written
      inputs (<data-dir>/importer/): items/, cards/, skills/, monsters/, drops/monsters/, bcards.toml,
      dialogs.toml, texts/, grids/, maps/, and from the capture (packet.txt, with the rules of
      <data-dir>/importer/capture/) portals/portals.toml, spawns/, shops/, recipes.toml, each replaced whole. The
      same inputs give the same bytes. A capture row the content would refuse is left out and listed; nothing is
      written if a row of the client's files is refused or the content refuses the result. Prints what was
      generated, then the capture's report. With --check nothing is written: it lists every generated file that
      differs, is missing or is extra, and fails when there is one.
  unpack <archive.NOS> <dir> [<prefix>]
      Writes the files of one of the client's packed archives into <dir>, as the client unpacks them: each record
      of a text archive (NSgtdData.NOS, NSlangData_<LANG>.NOS, NScliData_<LANG>.NOS) by its name, its rows ended
      by CR; each entry of an NT Data archive (NStcData.NOS: the grids) by its number. <prefix> goes before each
      name (uk_ for NScliData_UK.NOS's conststring.dat).
  game-data <client-dir> <content-dir>
      Imports the client's items, buff cards, skills, monsters, BCard templates, NPC dialogs and the texts
      of every language (<client-dir>/dat/, <client-dir>/lang/) into <content-dir>: items/, cards/, skills/,
      monsters/, the monsters' drop lists (drops/monsters/), bcards.toml and dialogs.toml are replaced whole,
      each text file it writes over the content's. Nothing is replaced if any row is refused or the content
      refuses the result; a write that fails part-way undoes the others. Prints what was imported and what was
      kept in `unknown`.
  grid-from-text <drawing.txt> <grid.bin>
      Writes the grid of a drawing ('.' walkable, '#' blocked; one line per row).
  check <content-dir>
      Loads and validates a content directory and lists every problem.
  diff <old-content-dir> <new-content-dir>
      Prints what changed from the first content directory to the second: the files, then each part's added,
      removed and changed IDs and the maps they touch (a content pull request's description).
  help
      Prints this text.";

/// The largest client file or archive the importer reads (the client's largest is a few MiB): a larger file is
/// refused before it is read into memory.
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

/// Runs a command line (without the program name); the exit code is 0 on success, 1 on a failure, 2 on a usage
/// error.
pub fn run(args: &[OsString]) -> ExitCode {
    let args: Vec<&Path> = args.iter().map(Path::new).collect();
    let command = args.first().and_then(|command| command.to_str());
    let result = match (command, args.get(1..).unwrap_or_default()) {
        (Some("build"), rest) if rest.len() <= 2 => match build_args(rest) {
            Some((check, data)) => build_data(&data, check),
            None => {
                eprintln!("{USAGE}");
                return ExitCode::from(2);
            }
        },
        (Some("unpack"), [archive, dir]) => unpack(archive, dir, ""),
        (Some("unpack"), [archive, dir, prefix]) => match prefix.to_str() {
            Some(prefix) => unpack(archive, dir, prefix),
            None => Err("the prefix is not UTF-8".to_owned()),
        },
        (Some("game-data"), [client, content]) => import_game_data(client, content),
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

/// The data folder `importer build` uses without one: `data/` of the repository (the importer's own crate is in
/// `tools/importer/`), else `data` in the working folder.
#[must_use]
pub fn default_data() -> PathBuf {
    let repository = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    match repository.canonicalize() {
        Ok(repository) if repository.is_dir() => repository,
        _ => PathBuf::from("data"),
    }
}

/// `build`'s arguments: `--check`, and the data folder (the default one when absent); `None` on a usage error.
fn build_args(args: &[&Path]) -> Option<(bool, PathBuf)> {
    let mut check = false;
    let mut data = None;
    for arg in args {
        if arg.as_os_str() == "--check" && !check {
            check = true;
        } else if data.is_none() && !arg.to_string_lossy().starts_with("--") {
            data = Some(arg.to_path_buf());
        } else {
            return None;
        }
    }
    Some((check, data.unwrap_or_else(default_data)))
}

fn build_data(data: &Path, check: bool) -> Result<(), String> {
    let built = build::generate(data).map_err(|problems| {
        let mut message = format!("{} problems, nothing written:", problems.len());
        for problem in &problems {
            message.push_str("\n  ");
            message.push_str(problem);
        }
        message
    })?;
    let differences = build::differences(&built, data)?;
    if check {
        if differences.is_empty() {
            println!(
                "{}: the {} generated files are up to date",
                data.display(),
                built.files.len()
            );
            return Ok(());
        }
        for (path, difference) in &differences {
            println!("{} {path}", difference.word());
        }
        return Err(format!(
            "{}: {} generated files are not what `importer build` writes: run it and commit the result",
            data.display(),
            differences.len()
        ));
    }
    print!("{}", built.report);
    if differences.is_empty() {
        println!(
            "{}: the {} generated files are up to date",
            data.display(),
            built.files.len()
        );
        return Ok(());
    }
    publish::replace(data, &built.files, &build::OWNED)?;
    println!(
        "{} generated files written to {} ({} changed)",
        built.files.len(),
        data.display(),
        differences.len()
    );
    Ok(())
}

fn unpack(archive: &Path, dir: &Path, prefix: &str) -> Result<(), String> {
    let bytes = read_at_most(archive, MAX_ARCHIVE).map_err(|error| format!("{}: {error}", archive.display()))?;
    fs::create_dir_all(dir).map_err(|error| format!("{}: {error}", dir.display()))?;
    let count = crate::unpack::unpack(&bytes, prefix, |name, bytes| {
        let path = dir.join(name);
        fs::write(&path, bytes).map_err(|error| format!("{}: {error}", path.display()))
    })
    .map_err(|error| format!("{}: {error}", archive.display()))?;
    println!("{count} files written to {}", dir.display());
    Ok(())
}

fn import_game_data(client: &Path, content: &Path) -> Result<(), String> {
    let imported = gamedata::import(&build::ClientFolder(client)).map_err(|problems| {
        let mut message = format!("{} problems, nothing written:", problems.len());
        for problem in &problems {
            message.push_str("\n  ");
            message.push_str(problem);
        }
        message
    })?;
    publish::replace(content, &imported.files, &gamedata::OWNED)?;
    print!("{}", imported.report);
    println!("{} files written to {}", imported.files.len(), content.display());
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
