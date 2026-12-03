//! The command line: `importer <command> <arguments>`.

use crate::maps::{self, grid_path};
use crate::portals::{self, SourceFile};
use content::{Grid, PORTALS_FOLDER};
use std::ffi::OsString;
use std::fs;
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::ExitCode;

/// The help text.
pub const USAGE: &str = "\
usage: importer <command> <arguments>

commands:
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
        (Some("maps"), [archive, content]) => import_maps(archive, content),
        (Some("portals"), [folder, content]) => import_portals(folder, content),
        (Some("grid-from-text"), [drawing, grid]) => grid_from_text(drawing, grid),
        (Some("check"), [content]) => check(content),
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
    println!(
        "{}: {} maps, {} portals, {} bytes of grids",
        content.display(),
        loaded.maps().len(),
        loaded.portals().len(),
        loaded.grid_bytes()
    );
    Ok(())
}
