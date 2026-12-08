//! The command line: `importer <command> <arguments>`.

use crate::build;
use crate::gamedata;
use crate::portals::{self, SourceFile};
use crate::publish;
use crate::reference;
use crate::upgrades;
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
  build [--check] [<data-dir>]
      Regenerates every generated file of the game data folder (default data/, from the repository's root) from
      the client's files (<data-dir>/client/: dat/, lang/, maps/, packet.txt) and the importer's hand-written
      inputs (<data-dir>/importer/): items/, cards/, skills/, monsters/, drops/monsters/, bcards.toml,
      dialogs.toml, texts/, grids/, maps/, and (from the capture) portals/, spawns/, shops/, recipes.toml, each
      replaced whole. The same inputs give the same bytes. Nothing is written if any row is refused or the content
      refuses the result. With --check nothing is written: it lists every generated file that differs, is missing
      or is extra, and fails when there is one.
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
  upgrades <reference-systems-dir> <content-dir>
      Converts the reference server's shell, carved rune, cellon and tattoo configuration (its systems/
      folder) into <content-dir>/upgrades/: shells.toml, runes.toml, cellons.toml, tattoos.toml (decision
      D69: run once; the files are ours from then on). The tattoo designs' cast numbers come from the
      content's skills. Nothing is written if any file is refused or the content refuses the result
      (a tattoo design naming a skill or item the content lacks).
  reference-data <reference-content-dir> <content-dir> [<second-reference-content-dir>]
      Converts the reference data's placements of monsters and NPCs, their shops and its map drops
      (systems/map_monster_placement, systems/map_npc_placement, systems/global_drops) into
      <content-dir>/spawns/ and shops/, replaced whole, and <content-dir>/drops/maps.toml (decision D80: run
      once; the files are ours from then on); its recipes (systems/recipes) into recipes.toml; its
      specialist, companion and upgrade tables into the tables of specialists.toml, companions.toml and
      upgrades/ the reference data holds, keeping the hand-written ones (a destination file that is
      missing is not written). The second reference folder, when given, gives the shell upgrade
      (systems/shell_upgrade_configuration.yaml and each option's upgrade_bonus). The monsters' own drop lists (drops/monsters/) are game-data's: the
      reference's (definitions/monsters) are only compared with them in the report. Every one of these four
      folders must exist with a .yaml file, else nothing is written. A row the content would refuse (a map,
      monster or item it lacks, a blocked cell, an id twice) is left out and listed. Prints the counts, what
      was left out, the fields not converted, and the drop comparison.
  social-data <reference-content-dir> <content-dir>
      Converts the reference data's family and NosBazaar configuration (systems/family_configuration.yaml,
      systems/bazaar_configuration.yaml) into <content-dir>/families.toml and bazaar.toml (decision D168: run
      once; the files are ours from then on). Only the values the reference data holds are replaced: the
      founding, deputies, rejoin cooldown, FXP levels and upgrade values; the page size, throttles and listings
      without a medal. The rest is the destination file's, or the official values when it has none. Nothing is
      written if a file or key is missing or the content refuses the result. Prints what was converted and what
      was not.
  portals <map_portals-dir> <content-dir>
      Converts the reference server's portal files (every .yaml and .yml file under <map_portals-dir>)
      to <content-dir>/portals/imported.toml. Nothing is written if any file is refused.
  capture <packet.txt> <importer-dir> <content-dir>
      Writes the portals, monster and NPC placements, shops and recipes the capture shows (packet.txt; the
      English shop names from the lang/ folder beside it), with the rules of <importer-dir>/capture/, into
      <content-dir>: portals/portals.toml, spawns/, shops/ and recipes.toml are replaced whole. Rows the
      content would refuse are listed, not written; nothing is written if the result is refused. Prints the
      counts, the rows excluded and refused, and the overrides used (docs/spec/content/capture.md).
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

/// The file `importer portals` writes, in the portal folder.
pub const IMPORTED_PORTALS: &str = "imported.toml";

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
        (Some("upgrades"), [systems, content]) => import_upgrades(systems, content),
        (Some("reference-data"), [reference, content]) => import_reference(reference, content, None),
        (Some("reference-data"), [reference, content, second]) => import_reference(reference, content, Some(second)),
        (Some("social-data"), [reference, content]) => import_social(reference, content),
        (Some("portals"), [folder, content]) => import_portals(folder, content),
        (Some("capture"), [packet, importer, content]) => import_capture(packet, importer, content),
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
    // Checked with the content's other files before anything is written: a design naming a skill or item the content
    // lacks is refused, not left out (`docs/spec/content/import.md` §10).
    publish::replace(content, &converted.files, &[])?;
    for note in &converted.notes {
        println!("{note}");
    }
    println!("{} files written to {}", converted.files.len(), content.display());
    Ok(())
}

/// The reference content folder.
struct ReferenceContent<'a>(&'a Path);

impl reference::Files for ReferenceContent<'_> {
    fn list(&self, folder: &str) -> Result<Vec<String>, String> {
        let path = self.0.join(folder);
        let entries = match fs::read_dir(&path) {
            Ok(entries) => entries,
            Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(Vec::new()),
            Err(error) => return Err(format!("{}: {error}", path.display())),
        };
        let mut names = Vec::new();
        for entry in entries {
            let entry = entry.map_err(|error| format!("{}: {error}", path.display()))?;
            if entry.file_type().is_ok_and(|kind| kind.is_file()) {
                names.push(entry.file_name().to_string_lossy().into_owned());
            }
        }
        names.sort();
        Ok(names)
    }

    fn read(&self, relative: &str) -> Result<String, String> {
        let path = self.0.join(relative);
        read_text(&path).map_err(|error| format!("{}: {error}", path.display()))
    }
}

fn import_reference(folder: &Path, content: &Path, second: Option<&Path>) -> Result<(), String> {
    for folder in std::iter::once(folder).chain(second) {
        if !folder.is_dir() {
            return Err(format!("{}: not a folder, nothing written", folder.display()));
        }
    }
    let loaded = content::load(content).map_err(|refused| format!("{}: {refused}", content.display()))?;
    let destination = ReferenceContent(content);
    let second = second.map(ReferenceContent);
    let others = crate::economy::Others {
        destination: Some(&destination),
        second: second.as_ref().map(|second| second as &dyn reference::Files),
    };
    let converted = reference::convert_with(&ReferenceContent(folder), &loaded, others).map_err(|errors| {
        let mut message = format!("{} problems, nothing written:", errors.len());
        for error in &errors {
            message.push_str("\n  ");
            message.push_str(error);
        }
        message
    })?;
    publish::replace(content, &converted.files, &reference::OWNED)?;
    print!("{}", converted.report);
    println!("{} files written to {}", converted.files.len(), content.display());
    Ok(())
}

fn import_social(folder: &Path, content: &Path) -> Result<(), String> {
    if !folder.is_dir() {
        return Err(format!("{}: not a folder, nothing written", folder.display()));
    }
    let loaded = content::load(content).map_err(|refused| format!("{}: {refused}", content.display()))?;
    let converted = crate::social::convert(&ReferenceContent(folder), &loaded).map_err(|errors| {
        let mut message = format!("{} problems, nothing written:", errors.len());
        for error in &errors {
            message.push_str("\n  ");
            message.push_str(error);
        }
        message
    })?;
    publish::replace(content, &converted.files, &[])?;
    print!("{}", converted.report);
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

fn import_capture(packet: &Path, importer: &Path, content: &Path) -> Result<(), String> {
    let loaded = content::load(content).map_err(|refused| format!("{}: {refused}", content.display()))?;
    let lang = packet.parent().unwrap_or(Path::new(".")).join("lang");
    let built = crate::capture::from_folders(packet, importer, &lang, &loaded)?;
    print!("{built}");
    publish::replace(content, &built.files, &crate::capture::OWNED)?;
    println!("{} files written to {}", built.files.len(), content.display());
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
