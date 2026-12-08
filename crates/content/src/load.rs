//! Reading a content folder (`docs/spec/content/format.md` §1).
//!
//! ```text
//! <root>/content.toml      the format: `format = 6`
//! <root>/world.toml        the world settings
//! <root>/maps/*.toml       map documents, any number of [[map]] per file
//! <root>/portals/*.toml    portal documents, any number of [[portal]] per file
//! <root>/grids/<n>.bin     the grid of client map n, as the client stores it
//! <root>/items/<nn>.toml   items of thousands nn (also cards/, skills/, monsters/)
//! <root>/upgrades/*.toml   shells.toml, runes.toml, cellons.toml, tattoos.toml
//! <root>/classes.toml      the class constants of the base stats
//! <root>/bcards.toml       the BCard templates' text keys
//! <root>/texts/<lang>/<table>.txt   the texts of a language
//! <root>/spawns/<map>.toml the placements of map <map>
//! <root>/drops/maps.toml   the map drops
//! <root>/drops/monsters/<nn>.toml   the drop lists of monsters of thousands nn
//! <root>/progression.toml  the progression tables and constants
//! <root>/specialists.toml  the specialist cards' rules and tables
//! <root>/companions.toml   the companions' rules and tables
//! <root>/dialogs.toml      what each NPC dialog's buttons send
//! <root>/shops/<map>.toml  the shops of map <map>'s NPCs
//! <root>/recipes.toml      the crafting recipes
//! <root>/upgrades/equipment.toml   the equipment upgrade rules
//! <root>/social.toml       chat, groups, friends and notes
//! <root>/families.toml     families
//! <root>/bazaar.toml       NosBazaar
//! ```
//!
//! Other entries of the root are not read; names starting with `.` are skipped; a grid no map uses is not read.
//! Loading a folder is [`crate::prepare`] from nothing with every file of the folder it reads.

use crate::kinds::map::MapDoc;
use crate::prepare::load_content;
use crate::problem::Located;
use crate::problem::{Location, Problem, Reason, Refused};
use crate::source::{
    BAZAAR_FILE, CARDS_FOLDER, CLASSES_FILE, COMPANIONS_FILE, ChangeSet, DIALOGS_FILE, DROPS_FOLDER, FAMILIES_FILE,
    FORMAT_FILE, FORMULA_FILE, FileKind, GRIDS_FOLDER, ITEMS_FOLDER, MAPS_FOLDER, MONSTER_DROPS_FOLDER,
    MONSTERS_FOLDER, PORTALS_FOLDER, PROGRESSION_FILE, Parsed, RECIPES_FILE, SHOPS_FOLDER, SKILLS_FOLDER, SOCIAL_FILE,
    SPAWNS_FOLDER, SPECIALISTS_FILE, Source, SourceFile, TEMPLATES_FILE, TEXTS_FOLDER, UPGRADES_FOLDER, WORLD_FILE,
};
use crate::version::{Content, ContentVersion};
use ids::MapId;
use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::path::Path;
use std::sync::Arc;

/// Loads and checks the content under `root` as [`ContentVersion::FIRST`].
///
/// # Errors
///
/// [`Refused`] with every problem found: unreadable files ([`read_folder`]), then everything [`crate::prepare`]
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
    let files = read_folder(root)?;
    load_content(files, version)
}

/// Loads and checks content given as files (every file of a content folder, by path relative to its root, as
/// [`read_folder`] gives them) as [`ContentVersion::FIRST`]: what [`load`] does once the folder is read. The importer
/// checks the content it is about to write with it, before writing anything.
///
/// # Errors
///
/// [`Refused`] with every problem [`crate::prepare`] finds.
pub fn load_files(files: ChangeSet) -> Result<Content, Refused> {
    load_content(files, ContentVersion::FIRST)
}

/// Every file of a content folder but the grids no map uses, as a change set of writes (the folder's whole content):
/// `content.toml`, `world.toml`, `classes.toml`, `bcards.toml`, every file of `maps/`, `portals/`, `items/`, `cards/`,
/// `skills/`, `monsters/`, `upgrades/` and of each language folder of `texts/`, the grid files of `grids/` that a map
/// of the folder draws on (`format.md` §1: the importer writes every grid of the client, the maps decide which are read), and
/// every other file of `grids/` (badly named: [`crate::prepare`] refuses it). Its paths are relative to `root`, with
/// `/`. A grid no map uses is listed, never read.
///
/// # Errors
///
/// [`Refused`] with every entry that could not be read (the root, a folder, a file), or that is not a file in a
/// content folder (a subfolder, a link, a name that is not UTF-8): a folder that cannot be read whole is not checked
/// further.
pub fn read_folder(root: &Path) -> Result<ChangeSet, Refused> {
    read_folder_under(root, &ChangeSet::new())
}

/// [`read_folder`] for a candidate that lays `over` on the folder (the development overlay): the grids read are those
/// the maps of the folder with `over` on top draw on. `over` itself is not in the result: the caller lays it on.
///
/// # Errors
///
/// As [`read_folder`].
pub fn read_folder_under(root: &Path, over: &ChangeSet) -> Result<ChangeSet, Refused> {
    read_folder_with(root, over, None, &mut |path| fs::read(path).map(Arc::from), &mut |_| {})
}

/// [`read_folder_under`] with another way to get a file's bytes: `read` is given the path of each file whose bytes the
/// result holds (`content.toml`, `world.toml`, `classes.toml`, `bcards.toml`, the files of `maps/`, `portals/` and
/// the game-data folders, then the texts, then the files of `grids/` that a map draws on, or that are badly named, in
/// that order) and answers its bytes, or the error of reading it
/// (`NotFound` for `content.toml` or `world.toml`: the file is not there). The grids a map draws on are found in the
/// bytes `read` answers for the map documents, with `over` laid on them. `listed` is given the path of each grid file
/// no map uses, in order: listed, never read, not in the result. The host's rescan uses it to read only the files
/// whose length or modification time changed, and the development watcher to look at every file's metadata
/// (`docs/spec/content/reload.md` §8): the folder's rules (which entries count, which are refused) stay here. A map
/// document `known` (the current version's source) holds with the same bytes is not parsed again to find its grids.
///
/// # Errors
///
/// As [`read_folder`]; an error of `read` is a [`Reason::Read`] problem of that file.
pub fn read_folder_with(
    root: &Path,
    over: &ChangeSet,
    known: Option<&Source>,
    read: &mut dyn FnMut(&Path) -> io::Result<Arc<[u8]>>,
    listed: &mut dyn FnMut(&Path),
) -> Result<ChangeSet, Refused> {
    let mut files = ChangeSet::new();
    let mut problems = Vec::new();
    if let Err(error) = fs::read_dir(root) {
        let problem = Problem::new(Location::file(root), Reason::Read(error.kind()));
        return Err(Refused::new(vec![problem]));
    }
    for file in [
        FORMAT_FILE,
        WORLD_FILE,
        CLASSES_FILE,
        FORMULA_FILE,
        TEMPLATES_FILE,
        PROGRESSION_FILE,
        SPECIALISTS_FILE,
        COMPANIONS_FILE,
        DIALOGS_FILE,
        RECIPES_FILE,
        SOCIAL_FILE,
        FAMILIES_FILE,
        BAZAAR_FILE,
    ] {
        match read(&root.join(file)) {
            Ok(bytes) => {
                files.write(file, bytes);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => problems.push(Problem::new(Location::file(file), Reason::Read(error.kind()))),
        }
    }
    for folder in [
        MAPS_FOLDER,
        PORTALS_FOLDER,
        ITEMS_FOLDER,
        CARDS_FOLDER,
        SKILLS_FOLDER,
        MONSTERS_FOLDER,
        UPGRADES_FOLDER,
        SPAWNS_FOLDER,
        SHOPS_FOLDER,
    ] {
        for (path, entry) in list_files(root, folder, &mut problems) {
            read_file(root, path, entry, read, &mut files, &mut problems);
        }
    }
    // Drops: `drops/maps.toml` and the folder `drops/monsters/`; any other folder in `drops/` is refused.
    for (path, entry) in list_files(root, DROPS_FOLDER, &mut problems) {
        if path == MONSTER_DROPS_FOLDER && entry.as_ref().is_ok_and(fs::FileType::is_dir) {
            for (path, entry) in list_files(root, MONSTER_DROPS_FOLDER, &mut problems) {
                read_file(root, path, entry, read, &mut files, &mut problems);
            }
        } else {
            read_file(root, path, entry, read, &mut files, &mut problems);
        }
    }
    // Texts are one folder per language: each language folder's files are listed as the other folders' are; a folder
    // named for no language is refused, even empty (its texts would never be read).
    for (path, entry) in list_files(root, TEXTS_FOLDER, &mut problems) {
        if entry.as_ref().is_ok_and(fs::FileType::is_dir) {
            let lang = path.rsplit('/').next().and_then(crate::kinds::text::Lang::from_code);
            if lang.is_none() {
                problems.push(Problem::new(Location::file(&path), Reason::UnexpectedFile));
                continue;
            }
            for (path, entry) in list_files(root, &path, &mut problems) {
                read_file(root, path, entry, read, &mut files, &mut problems);
            }
        } else {
            read_file(root, path, entry, read, &mut files, &mut problems);
        }
    }
    let grids = list_files(root, GRIDS_FOLDER, &mut problems);
    let used = used_grids(&files, over, known);
    for (path, entry) in grids {
        // A grid no map uses is listed, not read; an entry that is not a file is refused all the same.
        let unused = matches!(FileKind::of(&path), FileKind::Grid(client_map) if !used.contains(&client_map));
        if unused && entry.as_ref().is_ok_and(fs::FileType::is_file) {
            listed(&root.join(&path));
        } else {
            read_file(root, path, entry, read, &mut files, &mut problems);
        }
    }
    if problems.is_empty() {
        Ok(files)
    } else {
        Err(Refused::new(problems))
    }
}

/// The client maps the map documents of `files` with `over` laid on them draw on; a document `known` holds with the
/// same bytes is read from there, not parsed again. A file that does not parse names none: [`crate::prepare`] refuses
/// it.
fn used_grids(files: &ChangeSet, over: &ChangeSet, known: Option<&Source>) -> BTreeSet<MapId> {
    let mut candidate = files.clone();
    candidate.layer(over);
    let mut used = BTreeSet::new();
    let mut add = |maps: &[Located<MapDoc>]| {
        used.extend(
            maps.iter()
                .map(|map| MapId::new(map.doc.client_map.unwrap_or(map.doc.id))),
        );
    };
    for (path, bytes) in candidate.iter() {
        let (FileKind::Maps, Some(bytes)) = (FileKind::of(path), bytes) else {
            continue;
        };
        if let Some(maps) = known.and_then(|known| known.parsed_maps(path, bytes)) {
            add(maps);
        } else if let Ok(SourceFile {
            parsed: Parsed::Maps(maps),
            ..
        }) = SourceFile::read(path, FileKind::Maps, Arc::clone(bytes))
        {
            add(&maps);
        }
    }
    used
}

/// An entry of a folder of the root, by path: whether it is a file.
type Entry = io::Result<fs::FileType>;

/// The entries of a folder of the root, by name, as content paths; hidden entries (a name starting with `.`) are
/// skipped and a name that is not UTF-8 is a problem. A missing folder has none.
fn list_files(root: &Path, folder: &str, problems: &mut Vec<Problem>) -> Vec<(String, Entry)> {
    let entries = match fs::read_dir(root.join(folder)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Vec::new(),
        Err(error) => {
            problems.push(Problem::new(Location::file(folder), Reason::Read(error.kind())));
            return Vec::new();
        }
    };
    let mut found = Vec::new();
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
        found.push((name, entry.file_type()));
    }
    found.sort_by(|a, b| a.0.cmp(&b.0));
    let mut listed = Vec::with_capacity(found.len());
    for (name, kind) in found {
        match name.to_str() {
            Some(name) => listed.push((format!("{folder}/{name}"), kind)),
            None => {
                let shown = Path::new(folder).join(&name);
                problems.push(Problem::new(Location::file(shown), Reason::UnexpectedFile));
            }
        }
    }
    listed
}

/// Reads one listed entry into `files`: a file's bytes, or the problem of an entry that is not a file.
fn read_file(
    root: &Path,
    path: String,
    entry: Entry,
    read: &mut dyn FnMut(&Path) -> io::Result<Arc<[u8]>>,
    files: &mut ChangeSet,
    problems: &mut Vec<Problem>,
) {
    match entry {
        Ok(kind) if kind.is_file() => match read(&root.join(&path)) {
            Ok(bytes) => {
                files.write(path, bytes);
            }
            Err(error) => problems.push(Problem::new(Location::file(path), Reason::Read(error.kind()))),
        },
        Ok(_) => problems.push(Problem::new(Location::file(path), Reason::UnexpectedFile)),
        Err(error) => problems.push(Problem::new(Location::file(path), Reason::Read(error.kind()))),
    }
}
