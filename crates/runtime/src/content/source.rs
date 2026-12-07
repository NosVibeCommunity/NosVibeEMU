//! Where a change set comes from (`docs/spec/content/reload.md` §8): the folder rescan ([`FolderScan`]), the
//! development overlay's files ([`overlay_changes`], drawings included), and the folder's git commit ([`git_commit`]),
//! which the change log and `content.status` name.
//!
//! Everything here reads files: callers run it off the game threads and off the network runtime's workers (a
//! blocking thread).

use content::{
    CARDS_FOLDER, CELLONS_FILE, CLASSES_FILE, ChangeSet, GRIDS_FOLDER, Grid, ITEMS_FOLDER, MAP_DROPS_FILE, MAPS_FOLDER,
    MONSTER_DROPS_FOLDER, MONSTERS_FOLDER, PORTALS_FOLDER, PROGRESSION_FILE, RUNES_FILE, Refused, SHELLS_FILE,
    SKILLS_FOLDER, SPAWNS_FOLDER, Source, TATTOOS_FILE, TEMPLATES_FILE, TEXT_EXTENSION, TEXTS_FOLDER, Versions,
};
#[cfg(test)]
use game_api::CommandError;
use ids::MapId;
use serde_json::{Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime};

/// How recent a file's modification time may be for its length and time to be trusted: a file changed this close to
/// the scan that read it may change again within the same tick of a coarse file system clock (2 s on FAT, 1 s on
/// some network file systems) without its length or time changing, so the next scan reads it again.
pub(crate) const RACY_WINDOW: Duration = Duration::from_secs(2);

/// What a file looked like when a scan read it.
#[derive(Debug)]
struct Seen {
    len: u64,
    modified: Option<SystemTime>,
    /// Changed within [`RACY_WINDOW`] of the scan that read it: read again next time.
    racy: bool,
    bytes: Arc<[u8]>,
}

/// The folder rescan: every file of the content folder, reading only those whose length or modification time changed
/// since the last scan (or every file, `full`), comparing what it reads by bytes.
///
/// It keeps the bytes it read, shared with the versions made from them ([`FolderScan::share`]), so a file that did not
/// change is the same allocation in the scan and in the version's source, and comparing the two is a pointer
/// comparison.
#[derive(Debug)]
pub(crate) struct FolderScan {
    root: PathBuf,
    seen: BTreeMap<PathBuf, Seen>,
}

/// What a scan found.
#[derive(Debug)]
pub(crate) struct Scan {
    /// Every file the folder holds, as writes ([`content::read_folder`]'s form): what `Versions::changes_from` takes.
    pub files: ChangeSet,
    /// How many files were read (the others' length and time had not changed).
    pub read: usize,
    /// The bytes of the files read.
    pub read_bytes: u64,
}

impl FolderScan {
    /// A scan of the folder `root` that has read nothing yet: its first scan reads every file.
    pub(crate) fn new(root: PathBuf) -> Self {
        Self {
            root,
            seen: BTreeMap::new(),
        }
    }

    /// Scans the folder: every file it holds but the grids no map uses (the maps of the folder with `over`, the
    /// overlay, on top: [`content::read_folder_with`]), with its bytes. A file whose length and modification time are
    /// those of the last scan's reading (and not racy, [`RACY_WINDOW`]) is not read again; `full` reads every file. A
    /// file read again with the bytes it had keeps its earlier allocation. A grid no map uses is listed, never read,
    /// and forgotten: once a map draws on it, the scan that sees that map reads it. A map document `known` (the
    /// current version's source) holds with the same bytes is not parsed again to find the grids.
    ///
    /// # Errors
    ///
    /// [`Refused`] as [`content::read_folder`] refuses a folder; the files read are kept for the next scan.
    pub(crate) fn scan(&mut self, full: bool, over: &ChangeSet, known: Option<&Source>) -> Result<Scan, Refused> {
        let started = SystemTime::now();
        let mut next = BTreeMap::new();
        let (mut read, mut read_bytes) = (0, 0);
        let seen = &self.seen;
        let read_file = &mut |path: &Path| {
            let meta = fs::metadata(path)?;
            let (len, modified) = (meta.len(), meta.modified().ok());
            let earlier = seen.get(path);
            if let Some(earlier) = earlier
                && !full
                && !earlier.racy
                && modified.is_some()
                && earlier.modified == modified
                && earlier.len == len
            {
                let bytes = Arc::clone(&earlier.bytes);
                next.insert(
                    path.to_owned(),
                    Seen {
                        bytes: Arc::clone(&bytes),
                        ..*earlier
                    },
                );
                return Ok(bytes);
            }
            let fresh: Arc<[u8]> = fs::read(path)?.into();
            read += 1;
            read_bytes += fresh.len() as u64;
            let bytes = match earlier {
                Some(earlier) if *earlier.bytes == *fresh => Arc::clone(&earlier.bytes),
                _ => fresh,
            };
            let racy = modified.is_none_or(|modified| is_racy(modified, started));
            let len = bytes.len() as u64;
            next.insert(
                path.to_owned(),
                Seen {
                    len,
                    modified,
                    racy,
                    bytes: Arc::clone(&bytes),
                },
            );
            Ok(bytes)
        };
        let files = content::read_folder_with(&self.root, over, known, read_file, &mut |_| {});
        self.seen = next;
        files.map(|files| Scan {
            files,
            read,
            read_bytes,
        })
    }

    /// Takes `source`'s allocation for every file the scan holds with the same bytes: once a version is made from a
    /// scan (or the content the server started with, read by [`content::load`]), the scan and the version share their
    /// bytes, and the next comparison is a pointer comparison.
    pub(crate) fn share(&mut self, source: &Source) {
        for (path, bytes) in source.files() {
            if let Some(seen) = self.seen.get_mut(&self.root.join(path))
                && !Arc::ptr_eq(&seen.bytes, bytes)
                && *seen.bytes == **bytes
            {
                seen.bytes = Arc::clone(bytes);
            }
        }
    }
}

/// Whether a file modified at `modified` may still change within the same clock tick after a scan started at `scan`.
pub(crate) fn is_racy(modified: SystemTime, scan: SystemTime) -> bool {
    scan.duration_since(modified).map_or(true, |age| age < RACY_WINDOW)
}

/// The extension of a grid drawing in the overlay.
const DRAWING_EXTENSION: &str = "txt";

/// The change set of the files `content.overlay` is sent: a JSON object of path → the file's text, or `null` to
/// remove it. Paths are those of the content folder (`content.toml`, `world.toml`, `maps/<name>.toml`,
/// `portals/<name>.toml`, the game data: `items/`, `cards/`, `skills/` and `monsters/<nn>.toml`, the files of
/// `upgrades/`, `classes.toml`, `formula.toml`, `bcards.toml`, `texts/<lang>/<table>.txt`, the server data: `spawns/<map>.toml`,
/// `drops/maps.toml`, `drops/monsters/<nn>.toml`, `progression.toml`,
/// `specialists.toml`, `companions.toml`, the economy data: `dialogs.toml`, `shops/<map>.toml`, `recipes.toml`,
/// `upgrades/equipment.toml`); a grid is sent as a drawing,
/// `grids/<n>.txt` (`.` walkable, `#` blocked, one line per row:
/// `docs/spec/content/format.md`, "Grid drawings"), which becomes the grid file `grids/<n>.bin`.
///
/// # Errors
///
/// Every path refused, with why (`<path>: <reason>`), in path order; nothing is taken then.
pub fn overlay_changes(files: &Value) -> Result<ChangeSet, Vec<String>> {
    let Value::Object(files) = files else {
        return Err(vec!["files must be a JSON object of path → text or null".to_owned()]);
    };
    let mut changes = ChangeSet::new();
    let mut refused = Vec::new();
    for (path, value) in files {
        match overlay_file(path, value) {
            Ok((path, Some(bytes))) => {
                changes.write(path, bytes);
            }
            Ok((path, None)) => {
                changes.remove(path);
            }
            Err(why) => refused.push(format!("{path}: {why}")),
        }
    }
    if refused.is_empty() { Ok(changes) } else { Err(refused) }
}

/// One file of the overlay: its path in the content folder and its bytes (`None`: removed).
fn overlay_file(path: &str, value: &Value) -> Result<(String, Option<Vec<u8>>), String> {
    let text = match value {
        Value::String(text) => Some(text.as_str()),
        Value::Null => None,
        _ => return Err("the value must be the file's text, or null to remove it".to_owned()),
    };
    if let Some(name) = path.strip_prefix(GRIDS_FOLDER).and_then(|rest| rest.strip_prefix('/')) {
        let Some(map) = name
            .strip_suffix(DRAWING_EXTENSION)
            .and_then(|stem| stem.strip_suffix('.'))
            .and_then(grid_number)
        else {
            return Err(format!(
                "a grid is sent as a drawing, `{GRIDS_FOLDER}/<n>.{DRAWING_EXTENSION}` ('.' walkable, '#' blocked), \
                 n its client map"
            ));
        };
        let bytes = text
            .map(|text| Grid::from_text(text).map(|grid| grid.to_bytes()))
            .transpose()
            .map_err(|error| format!("the drawing is not a grid: {error}"))?;
        return Ok((content::grid_path(map), bytes));
    }
    if !is_document_path(path) {
        return Err(
            "not a content file: content.toml, world.toml, maps/<name>.toml, portals/<name>.toml, grids/<n>.txt, \
             items|cards|skills|monsters/<nn>.toml, upgrades/<file>.toml, classes.toml, formula.toml, bcards.toml, \
             texts/<lang>/<table>.txt, spawns/<map>.toml, drops/maps.toml, drops/monsters/<nn>.toml, \
             progression.toml, specialists.toml, companions.toml, dialogs.toml, shops/<map>.toml or recipes.toml"
                .to_owned(),
        );
    }
    Ok((path.to_owned(), text.map(|text| text.as_bytes().to_vec())))
}

/// Whether a path is a document of the content folder: a TOML file, or a text file of `texts/`. A game-data file
/// named against its folder's rule (`items/a.toml`, `texts/xx/item.txt`) passes here and is refused by the prepare.
fn is_document_path(path: &str) -> bool {
    if [
        content::FORMAT_FILE,
        content::WORLD_FILE,
        CLASSES_FILE,
        content::FORMULA_FILE,
        TEMPLATES_FILE,
        SHELLS_FILE,
        RUNES_FILE,
        CELLONS_FILE,
        TATTOOS_FILE,
        MAP_DROPS_FILE,
        PROGRESSION_FILE,
        content::SPECIALISTS_FILE,
        content::COMPANIONS_FILE,
        content::DIALOGS_FILE,
        content::RECIPES_FILE,
        content::EQUIPMENT_FILE,
    ]
    .contains(&path)
    {
        return true;
    }
    let Some((folder, name)) = path.split_once('/') else {
        return false;
    };
    if let Some(file) = path
        .strip_prefix(MONSTER_DROPS_FOLDER)
        .and_then(|rest| rest.strip_prefix('/'))
    {
        return plain_name(file, "toml");
    }
    if folder == TEXTS_FOLDER {
        return name
            .split_once('/')
            .is_some_and(|(lang, file)| plain_name(lang, "") && plain_name(file, TEXT_EXTENSION));
    }
    [
        MAPS_FOLDER,
        PORTALS_FOLDER,
        ITEMS_FOLDER,
        CARDS_FOLDER,
        SKILLS_FOLDER,
        MONSTERS_FOLDER,
        SPAWNS_FOLDER,
        content::SHOPS_FOLDER,
    ]
    .contains(&folder)
        && plain_name(name, "toml")
}

/// A file name of one level, not hidden, with the extension `extension` and a stem (none when `extension` is empty).
fn plain_name(name: &str, extension: &str) -> bool {
    let stem = if extension.is_empty() {
        Some(name)
    } else {
        name.strip_suffix(extension).and_then(|stem| stem.strip_suffix('.'))
    };
    stem.is_some_and(|stem| !stem.is_empty()) && !name.starts_with('.') && !name.contains(['/', '\\'])
}

/// A client map number written without leading zeros, as grid files are named.
fn grid_number(stem: &str) -> Option<MapId> {
    let canonical =
        !stem.is_empty() && stem.bytes().all(|byte| byte.is_ascii_digit()) && (stem == "0" || !stem.starts_with('0'));
    canonical.then(|| stem.parse().ok().map(MapId::new)).flatten()
}

/// `content.overlay`: clears the overlay when asked, then lays the files over it; refused files change nothing.
#[cfg(test)]
pub(crate) fn overlay(versions: &mut Versions, args: &str) -> Result<Value, CommandError> {
    match super::commands::ContentCall::read("content.overlay", args)? {
        super::commands::ContentCall::Overlay {
            clear,
            drop_plan,
            files,
        } => Ok(apply_overlay(versions, clear, drop_plan, files.as_ref())),
        _ => Err(CommandError::Unknown),
    }
}

/// `content.overlay`'s work once its arguments are read: clears the overlay when `clear`, drops the staged plan when
/// `drop_plan`, then lays `files` (path → text or `null`, as [`overlay_changes`] reads them) over it; the answer,
/// `{overlay}` or `{refused, overlay}`. A refused path changes nothing, the clear and the drop included. The simulator
/// of the scenario runner answers the command with it.
pub fn apply_overlay(versions: &mut Versions, clear: bool, drop_plan: bool, files: Option<&Value>) -> Value {
    let changes = match files.map(overlay_changes).transpose() {
        Ok(changes) => changes,
        Err(refused) => return json!({ "refused": refused, "overlay": overlay_paths(versions.overlay()) }),
    };
    if clear {
        versions.clear_overlay();
    }
    if drop_plan {
        versions.drop_staged();
    }
    if let Some(changes) = changes {
        versions.add_overlay(&changes);
    }
    json!({ "overlay": overlay_paths(versions.overlay()) })
}

/// The overlay's paths, in order: each with the length of its bytes, or removed.
pub fn overlay_paths(overlay: &ChangeSet) -> Value {
    overlay
        .iter()
        .map(|(path, bytes)| match bytes {
            Some(bytes) => json!({ "path": path, "bytes": bytes.len() }),
            None => json!({ "path": path, "removed": true }),
        })
        .collect()
}

/// The commit a content folder is checked out at, read from its repository's files (no `git` process).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct GitCommit {
    /// The commit's hash, in hex (40 digits, or 64 in a SHA-256 repository).
    pub commit: String,
    /// The branch or tag checked out (`refs/heads/main`); none when the head is detached (a checked-out tag).
    pub reference: Option<String>,
}

/// How many symbolic references [`git_commit`] follows before it gives up (a loop).
const MAX_REF_DEPTH: usize = 5;

/// The commit the repository holding `folder` (its own `.git`, or the nearest of its parents') has checked out: its
/// `HEAD`, a symbolic reference followed through loose references, then `packed-refs`. A worktree's or submodule's
/// `.git` file (`gitdir: <path>`) and a worktree's `commondir` are followed. Whether the folder has changes not
/// committed is not read (that needs the index). `None` when there is no repository, the head names no commit yet,
/// or the files are not of a form this reads (the reftable format among them).
///
/// Every file read is a regular file, read up to a bound, inside the repository folder or its common folder once
/// both are resolved (a reference that is a link, or that resolves outside, is not followed); an empty `gitdir:` or
/// `commondir` is refused (it would name the work tree itself).
pub(crate) fn git_commit(folder: &Path) -> Option<GitCommit> {
    let folder = fs::canonicalize(folder).unwrap_or_else(|_| folder.to_owned());
    let git_dir = folder.ancestors().find_map(git_dir_of)?;
    let commondir = git_dir.join("commondir");
    let common = if fs::symlink_metadata(&commondir).is_ok() {
        let text = small_file(&commondir, MAX_REF_FILE)?;
        if text.is_empty() {
            return None;
        }
        directory(&git_dir.join(text))?
    } else {
        git_dir.clone()
    };
    let head = inside(&git_dir, "HEAD").and_then(|head| small_file(&head, MAX_REF_FILE))?;
    let Some(mut reference) = head.strip_prefix("ref:").map(|name| name.trim().to_owned()) else {
        return hex(&head).map(|commit| GitCommit {
            commit,
            reference: None,
        });
    };
    let head_reference = reference.clone();
    for _ in 0..MAX_REF_DEPTH {
        if !is_ref_name(&reference) {
            return None;
        }
        let loose = [&git_dir, &common]
            .into_iter()
            .find_map(|base| inside(base, &reference).and_then(|file| small_file(&file, MAX_REF_FILE)));
        let target = match loose {
            Some(target) => target,
            None => {
                return packed_ref(&common, &reference).map(|commit| GitCommit {
                    commit,
                    reference: Some(head_reference),
                });
            }
        };
        match target.strip_prefix("ref:") {
            Some(next) => reference = next.trim().to_owned(),
            None => {
                return hex(&target).map(|commit| GitCommit {
                    commit,
                    reference: Some(head_reference),
                });
            }
        }
    }
    None
}

/// The repository folder of a work tree folder, resolved: its `.git` folder, or the folder a `.git` file names (not
/// empty).
fn git_dir_of(folder: &Path) -> Option<PathBuf> {
    let dot_git = folder.join(".git");
    let meta = fs::metadata(&dot_git).ok()?;
    if meta.is_dir() {
        return directory(&dot_git);
    }
    let text = small_file(&dot_git, MAX_REF_FILE)?;
    let target = text.strip_prefix("gitdir:")?.trim();
    if target.is_empty() {
        return None;
    }
    directory(&folder.join(target))
}

/// A folder, resolved (links followed, `..` gone); `None` when it is not one.
fn directory(path: &Path) -> Option<PathBuf> {
    let resolved = fs::canonicalize(path).ok()?;
    resolved.is_dir().then_some(resolved)
}

/// The file `name` (a path relative to `base`, a resolved folder) when it is a regular file, not a link, and resolves
/// inside `base`.
fn inside(base: &Path, name: &str) -> Option<PathBuf> {
    let path = base.join(name);
    if !fs::symlink_metadata(&path).ok()?.file_type().is_file() {
        return None;
    }
    let resolved = fs::canonicalize(&path).ok()?;
    resolved.starts_with(base).then_some(resolved)
}

/// The largest reference file read: a hash or `ref: <name>` is far shorter.
const MAX_REF_FILE: u64 = 4096;

/// The largest `packed-refs` read: a repository with tens of thousands of references.
const MAX_PACKED_REFS: u64 = 16 * 1024 * 1024;

/// A regular file (not a link) of at most `max` bytes, trimmed; `None` when it is not one or cannot be read. The read
/// itself stops past `max` (a file that grows meanwhile).
fn small_file(path: &Path, max: u64) -> Option<String> {
    let meta = fs::symlink_metadata(path).ok()?;
    if !meta.file_type().is_file() || meta.len() > max {
        return None;
    }
    let mut text = String::new();
    fs::File::open(path)
        .ok()?
        .take(max + 1)
        .read_to_string(&mut text)
        .ok()?;
    (text.len() as u64 <= max).then(|| text.trim().to_owned())
}

/// Whether a reference name stays inside the repository folder: `refs/...` without empty, `.` or `..` parts.
fn is_ref_name(name: &str) -> bool {
    name.starts_with("refs/")
        && !name.contains('\\')
        && name
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

/// A commit hash: 40 or 64 hex digits, in lowercase.
fn hex(text: &str) -> Option<String> {
    let valid = (text.len() == 40 || text.len() == 64) && text.bytes().all(|byte| byte.is_ascii_hexdigit());
    valid.then(|| text.to_ascii_lowercase())
}

/// The commit of `reference` in the repository's `packed-refs` (`<hash> <name>` lines; `#` and peeled `^` lines are
/// skipped).
fn packed_ref(common: &Path, reference: &str) -> Option<String> {
    let text = inside(common, "packed-refs").and_then(|file| small_file(&file, MAX_PACKED_REFS))?;
    text.lines()
        .filter(|line| !line.starts_with('#') && !line.starts_with('^'))
        .find_map(|line| {
            let (hash, name) = line.split_once(' ')?;
            (name.trim() == reference).then(|| hex(hash)).flatten()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// A scratch folder under the system's temporary folder, removed when dropped.
    pub(crate) struct Scratch(PathBuf);

    impl Scratch {
        pub(crate) fn new(name: &str) -> Self {
            let root = std::env::temp_dir().join(format!("nosvibe-sources-{}-{name}", std::process::id()));
            let _ = fs::remove_dir_all(&root);
            fs::create_dir_all(&root).unwrap();
            Self(root)
        }

        pub(crate) fn path(&self) -> &Path {
            &self.0
        }

        pub(crate) fn write(&self, file: &str, bytes: impl AsRef<[u8]>) -> &Self {
            let path = self.0.join(file);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(path, bytes).unwrap();
            self
        }

        /// Sets a file's modification time.
        pub(crate) fn touch(&self, file: &str, modified: SystemTime) {
            fs::File::options()
                .write(true)
                .open(self.0.join(file))
                .unwrap()
                .set_modified(modified)
                .unwrap();
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// A fixed time long ago: not racy.
    fn old() -> SystemTime {
        SystemTime::UNIX_EPOCH + Duration::from_secs(1_700_000_000)
    }

    /// A map on grid 1 (37 bytes), and the same length with another table name.
    const MAP: &str = "[[map]]\nid = 1\nname_id = 7\nmusic = 3\n";
    const MOP: &str = "[[mop]]\nid = 1\nname_id = 7\nmusic = 3\n";

    fn folder(name: &str) -> Scratch {
        let scratch = Scratch::new(name);
        scratch
            .write("content.toml", "format = 5\n")
            .write("maps/a.toml", MAP)
            .write("grids/1.bin", [1, 0, 1, 0, 0]);
        for file in ["content.toml", "maps/a.toml", "grids/1.bin"] {
            scratch.touch(file, old());
        }
        scratch
    }

    fn bytes_of<'s>(scan: &'s Scan, path: &str) -> &'s Arc<[u8]> {
        scan.files.get(path).flatten().unwrap()
    }

    #[test]
    fn a_rescan_reads_only_files_whose_length_or_time_changed() {
        let scratch = folder("rescan");
        let mut scan = FolderScan::new(scratch.path().to_owned());
        let first = scan.scan(false, &ChangeSet::new(), None).unwrap();
        assert_eq!((first.read, first.files.len(), first.read_bytes), (3, 3, 11 + 37 + 5));

        let again = scan.scan(false, &ChangeSet::new(), None).unwrap();
        assert_eq!(again.read, 0, "nothing changed: nothing read");
        assert!(Arc::ptr_eq(
            bytes_of(&first, "maps/a.toml"),
            bytes_of(&again, "maps/a.toml")
        ));

        // Same length, another time: read and compared; the same bytes keep their allocation.
        scratch.touch("maps/a.toml", old() + Duration::from_secs(1));
        let touched = scan.scan(false, &ChangeSet::new(), None).unwrap();
        assert_eq!(touched.read, 1);
        assert!(Arc::ptr_eq(
            bytes_of(&first, "maps/a.toml"),
            bytes_of(&touched, "maps/a.toml")
        ));

        // Other bytes of another length, the time put back: the length alone tells.
        scratch.write("maps/a.toml", format!("{MAP}\n"));
        scratch.touch("maps/a.toml", old() + Duration::from_secs(1));
        let longer = scan.scan(false, &ChangeSet::new(), None).unwrap();
        assert_eq!(longer.read, 1);
        assert_eq!(&**bytes_of(&longer, "maps/a.toml"), format!("{MAP}\n").as_bytes());
    }

    #[test]
    fn same_length_and_time_is_not_read_again_unless_full() {
        let scratch = folder("full");
        let mut scan = FolderScan::new(scratch.path().to_owned());
        scan.scan(false, &ChangeSet::new(), None).unwrap();
        // Rewritten with the same length, its time put back: only `full` sees it.
        scratch.write("maps/a.toml", MOP);
        scratch.touch("maps/a.toml", old());
        let quick = scan.scan(false, &ChangeSet::new(), None).unwrap();
        assert_eq!(&**bytes_of(&quick, "maps/a.toml"), MAP.as_bytes());
        let full = scan.scan(true, &ChangeSet::new(), None).unwrap();
        // The map no longer parses: no map draws on grid 1, which is listed, not read.
        assert_eq!(full.read, 2);
        assert_eq!(&**bytes_of(&full, "maps/a.toml"), MOP.as_bytes());
        assert!(full.files.get("grids/1.bin").is_none());
    }

    #[test]
    fn a_file_changed_just_before_the_scan_is_read_again_by_the_next() {
        let scratch = folder("racy");
        scratch.touch("maps/a.toml", SystemTime::now());
        let mut scan = FolderScan::new(scratch.path().to_owned());
        scan.scan(false, &ChangeSet::new(), None).unwrap();
        // Within the racy window: same length, same time, but read again.
        let modified = fs::metadata(scratch.path().join("maps/a.toml"))
            .unwrap()
            .modified()
            .unwrap();
        scratch.write("maps/a.toml", MOP);
        scratch.touch("maps/a.toml", modified);
        let next = scan.scan(false, &ChangeSet::new(), None).unwrap();
        assert_eq!(next.read, 1);
        assert_eq!(&**bytes_of(&next, "maps/a.toml"), MOP.as_bytes());
    }

    #[test]
    fn files_added_and_removed_are_seen() {
        let scratch = folder("added");
        let mut scan = FolderScan::new(scratch.path().to_owned());
        scan.scan(false, &ChangeSet::new(), None).unwrap();
        scratch.write("portals/p.toml", "");
        fs::remove_file(scratch.path().join("grids/1.bin")).unwrap();
        let next = scan.scan(false, &ChangeSet::new(), None).unwrap();
        let paths: Vec<_> = next.files.iter().map(|(path, _)| path).collect();
        assert_eq!(paths, ["content.toml", "maps/a.toml", "portals/p.toml"]);
        assert_eq!(next.read, 1);
    }

    /// Only the grids a map draws on are read: those of the folder's maps and of the overlay's; a grid a change newly
    /// draws on is read by the scan that sees the change.
    #[test]
    fn a_scan_reads_only_the_grids_the_maps_use() {
        let scratch = folder("used");
        scratch
            .write("grids/2.bin", [1, 0, 1, 0, 0])
            .write("grids/3.bin", [1, 0, 1, 0, 0]);
        scratch.touch("grids/2.bin", old());
        scratch.touch("grids/3.bin", old());
        let mut scan = FolderScan::new(scratch.path().to_owned());
        let first = scan.scan(false, &ChangeSet::new(), None).unwrap();
        let paths: Vec<_> = first.files.iter().map(|(path, _)| path).collect();
        assert_eq!(paths, ["content.toml", "grids/1.bin", "maps/a.toml"]);
        assert_eq!(first.read, 3);
        // The overlay draws a map on grid 2: read, though no folder map uses it.
        let mut over = ChangeSet::new();
        over.write("maps/b.toml", MAP.replace("id = 1", "id = 2").into_bytes());
        let under = scan.scan(false, &over, None).unwrap();
        assert!(under.files.get("grids/2.bin").is_some());
        assert_eq!(under.read, 1);
        // The folder's map moves to grid 3: read; grid 1 is no longer in the files.
        scratch.write("maps/a.toml", MAP.replace("id = 1", "id = 3"));
        scratch.touch("maps/a.toml", old() + Duration::from_secs(1));
        let moved = scan.scan(false, &ChangeSet::new(), None).unwrap();
        let paths: Vec<_> = moved.files.iter().map(|(path, _)| path).collect();
        assert_eq!(paths, ["content.toml", "grids/3.bin", "maps/a.toml"]);
        assert_eq!(moved.read, 2);
    }

    #[test]
    fn a_refused_folder_keeps_what_was_read() {
        let scratch = folder("refused");
        scratch.write("maps/nested/x.toml", "");
        let mut scan = FolderScan::new(scratch.path().to_owned());
        let refused = scan.scan(false, &ChangeSet::new(), None).unwrap_err();
        assert_eq!(refused.problems().len(), 1);
        fs::remove_dir_all(scratch.path().join("maps/nested")).unwrap();
        assert_eq!(scan.scan(false, &ChangeSet::new(), None).unwrap().read, 0);
    }

    #[test]
    fn a_scan_shares_the_bytes_of_a_version_made_from_the_same_files() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content");
        let loaded = content::load(&root).unwrap();
        let mut scan = FolderScan::new(root);
        let first = scan.scan(false, &ChangeSet::new(), None).unwrap();
        let path = "maps/maps.toml";
        assert!(!Arc::ptr_eq(
            bytes_of(&first, path),
            loaded.source().file(path).unwrap()
        ));
        scan.share(loaded.source());
        let shared = scan.scan(false, &ChangeSet::new(), None).unwrap();
        assert!(Arc::ptr_eq(
            bytes_of(&shared, path),
            loaded.source().file(path).unwrap()
        ));
        assert!(shared.files.relative_to(loaded.source()).is_empty());
    }

    #[test]
    fn the_overlay_takes_documents_drawings_and_removals() {
        let changes = overlay_changes(&json!({
            "maps/extra.toml": "[[map]]\n",
            "portals/portals.toml": null,
            "grids/7.txt": "##\n#.\n",
            "grids/8.txt": null,
            "world.toml": "x = 1\n",
        }))
        .unwrap();
        let entries: Vec<_> = changes
            .iter()
            .map(|(path, bytes)| (path, bytes.map(|b| b.to_vec())))
            .collect();
        assert_eq!(
            entries,
            [
                ("grids/7.bin", Some(vec![2, 0, 2, 0, 1, 1, 1, 0])),
                ("grids/8.bin", None),
                ("maps/extra.toml", Some(b"[[map]]\n".to_vec())),
                ("portals/portals.toml", None),
                ("world.toml", Some(b"x = 1\n".to_vec())),
            ]
        );
    }

    #[test]
    fn the_overlay_refuses_what_is_not_a_content_file_and_takes_nothing() {
        let refused = overlay_changes(&json!({
            "maps/ok.toml": "",
            "README.md": "x",
            "maps/.hidden.toml": "",
            "maps/sub/x.toml": "",
            "maps/.toml": "",
            "grids/1.bin": "binary",
            "grids/01.txt": ".",
            "grids/70000.txt": ".",
            "grids/2.txt": ".x",
            "portals/p.toml": 3,
            "../world.toml": "",
        }))
        .unwrap_err();
        let paths: Vec<_> = refused.iter().map(|why| why.split(':').next().unwrap()).collect();
        assert_eq!(
            paths,
            [
                "../world.toml",
                "README.md",
                "grids/01.txt",
                "grids/1.bin",
                "grids/2.txt",
                "grids/70000.txt",
                "maps/.hidden.toml",
                "maps/.toml",
                "maps/sub/x.toml",
                "portals/p.toml",
            ]
        );
        assert!(overlay_changes(&json!(["maps/a.toml"])).is_err());
    }

    /// The game data is laid over too: the chunks of items, cards, skills and monsters, the upgrade tables, the
    /// classes, the templates and the texts; other files of those folders are refused.
    #[test]
    fn the_overlay_takes_the_game_data() {
        let taken = overlay_changes(&json!({
            "items/02.toml": "",
            "cards/00.toml": "",
            "skills/00.toml": null,
            "monsters/01.toml": "",
            "upgrades/runes.toml": "",
            "classes.toml": "",
            "bcards.toml": "",
            "texts/uk/item.txt": "",
        }))
        .unwrap();
        assert_eq!(taken.len(), 8);
        let refused = overlay_changes(&json!({
            "items/02.txt": "",
            "items/sub/02.toml": "",
            "upgrades/other.toml": "",
            "texts/item.txt": "",
            "texts/uk/.item.txt": "",
            "texts/uk/item.toml": "",
        }))
        .unwrap_err();
        assert_eq!(refused.len(), 6, "{refused:?}");
    }

    #[test]
    fn the_overlay_command_lays_clears_and_refuses_atomically() {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content");
        let mut versions = Versions::new(content::load(&root).unwrap(), content::Origin::Start, 0, 8);
        let answer = overlay(
            &mut versions,
            "\nfiles={\"maps/b.toml\": \"\", \"portals/portals.toml\": null}",
        )
        .unwrap();
        assert_eq!(
            answer,
            json!({ "overlay": [
                { "path": "maps/b.toml", "bytes": 0 },
                { "path": "portals/portals.toml", "removed": true },
            ] })
        );
        // A refused file: nothing changes, not even the clear asked with it.
        let answer = overlay(
            &mut versions,
            "clear=yes\nfiles={\"maps/c.toml\": \"\", \"x.md\": \"\"}",
        )
        .unwrap();
        assert_eq!(answer["refused"].as_array().map(Vec::len), Some(1));
        assert_eq!(versions.overlay().len(), 2);
        // Cleared, then the new files.
        let answer = overlay(&mut versions, "clear=yes\nfiles={\"grids/1.txt\": \"..\"}").unwrap();
        assert_eq!(answer, json!({ "overlay": [{ "path": "grids/1.bin", "bytes": 6 }] }));
        assert_eq!(overlay(&mut versions, "clear=yes").unwrap(), json!({ "overlay": [] }));
        // A test's reset drops the staged plan too.
        let prepared = Arc::new(versions.prepare(ChangeSet::new()).unwrap());
        versions.stage(prepared, ChangeSet::new());
        assert!(versions.staged().is_some());
        overlay(&mut versions, "clear=yes\ndrop_plan=yes").unwrap();
        assert!(versions.staged().is_none());
        assert_eq!(
            overlay(&mut versions, "\nfiles=[").unwrap_err(),
            CommandError::Usage(
                "content.overlay [clear=yes] [drop_plan=yes] [files=<JSON object: path → text or null>]"
            )
        );
    }

    const COMMIT: &str = "0123456789abcdef0123456789abcdef01234567";
    const OTHER: &str = "89abcdef0123456789abcdef0123456789abcdef";

    #[test]
    fn the_commit_of_a_branch_is_read_from_its_loose_reference() {
        let repo = Scratch::new("git-loose");
        repo.write(".git/HEAD", "ref: refs/heads/main\n")
            .write(".git/refs/heads/main", format!("{COMMIT}\n"))
            .write("content/maps/a.toml", "");
        let expected = Some(GitCommit {
            commit: COMMIT.into(),
            reference: Some("refs/heads/main".into()),
        });
        assert_eq!(git_commit(repo.path()), expected);
        // A folder inside the work tree: the nearest repository.
        assert_eq!(git_commit(&repo.path().join("content")), expected);
    }

    #[test]
    fn a_packed_reference_and_a_detached_head_are_read() {
        let repo = Scratch::new("git-packed");
        repo.write(".git/HEAD", "ref: refs/tags/release-2026-12-04\n").write(
            ".git/packed-refs",
            format!("# pack-refs with: peeled fully-peeled sorted\n{OTHER} refs/heads/dev\n{COMMIT} refs/tags/release-2026-12-04\n^{OTHER}\n"),
        );
        assert_eq!(
            git_commit(repo.path()),
            Some(GitCommit {
                commit: COMMIT.into(),
                reference: Some("refs/tags/release-2026-12-04".into()),
            })
        );
        repo.write(".git/HEAD", format!("{}\n", OTHER.to_ascii_uppercase()));
        assert_eq!(
            git_commit(repo.path()),
            Some(GitCommit {
                commit: OTHER.into(),
                reference: None,
            })
        );
    }

    #[test]
    fn a_worktree_reads_its_head_and_the_common_references() {
        let repo = Scratch::new("git-worktree");
        repo.write("main/.git/refs/heads/topic", format!("{COMMIT}\n"))
            .write("main/.git/worktrees/wt/HEAD", "ref: refs/heads/topic\n")
            .write("main/.git/worktrees/wt/commondir", "../..\n")
            .write(
                "wt/.git",
                format!("gitdir: {}\n", repo.path().join("main/.git/worktrees/wt").display()),
            );
        assert_eq!(
            git_commit(&repo.path().join("wt")),
            Some(GitCommit {
                commit: COMMIT.into(),
                reference: Some("refs/heads/topic".into()),
            })
        );
    }

    #[test]
    fn no_commit_when_there_is_none_to_read() {
        let repo = Scratch::new("git-none");
        // An unborn branch.
        repo.write(".git/HEAD", "ref: refs/heads/main\n");
        assert_eq!(git_commit(repo.path()), None);
        // A reference outside the repository, a bad hash, a loop.
        repo.write(".git/HEAD", "ref: refs/../../secret\n");
        assert_eq!(git_commit(repo.path()), None);
        repo.write(".git/HEAD", "ref: refs/heads/main\n")
            .write(".git/refs/heads/main", "not a hash\n");
        assert_eq!(git_commit(repo.path()), None);
        repo.write(".git/refs/heads/main", "ref: refs/heads/main\n");
        assert_eq!(git_commit(repo.path()), None);
    }

    /// Council P3B (U12): a loose reference that is a link (to a file outside the repository) is not followed, nor a
    /// reference folder that leads outside; `packed-refs` as a link is not read.
    #[cfg(unix)]
    #[test]
    fn a_reference_that_is_a_link_is_not_followed() {
        let repo = Scratch::new("git-link");
        repo.write("outside/main", format!("{COMMIT}\n"))
            .write("outside/packed", format!("{COMMIT} refs/heads/main\n"))
            .write(".git/HEAD", "ref: refs/heads/main\n");
        fs::create_dir_all(repo.path().join(".git/refs/heads")).unwrap();
        std::os::unix::fs::symlink(
            repo.path().join("outside/main"),
            repo.path().join(".git/refs/heads/main"),
        )
        .unwrap();
        assert_eq!(git_commit(repo.path()), None);
        fs::remove_file(repo.path().join(".git/refs/heads/main")).unwrap();
        // A folder of references that is a link outside.
        fs::remove_dir(repo.path().join(".git/refs/heads")).unwrap();
        std::os::unix::fs::symlink(repo.path().join("outside"), repo.path().join(".git/refs/heads")).unwrap();
        assert_eq!(git_commit(repo.path()), None);
        std::os::unix::fs::symlink(repo.path().join("outside/packed"), repo.path().join(".git/packed-refs")).unwrap();
        assert_eq!(git_commit(repo.path()), None);
    }

    /// U12: an empty `gitdir:` or `commondir` is refused (it would make the work tree the repository), and a
    /// `commondir` too large is not read.
    #[test]
    fn empty_or_oversized_repository_pointers_are_refused() {
        let repo = Scratch::new("git-empty");
        repo.write("content/.git", "gitdir:   \n")
            .write("content/refs/heads/main", format!("{COMMIT}\n"))
            .write("content/HEAD", "ref: refs/heads/main\n");
        assert_eq!(git_commit(&repo.path().join("content")), None);
        let wt = Scratch::new("git-commondir");
        wt.write(".git/HEAD", "ref: refs/heads/main\n")
            .write(".git/refs/heads/main", format!("{COMMIT}\n"))
            .write(".git/commondir", "\n");
        assert_eq!(git_commit(wt.path()), None);
        wt.write(".git/commondir", "x".repeat(8192));
        assert_eq!(git_commit(wt.path()), None);
        wt.write(".git/commondir", ".\n");
        assert_eq!(
            git_commit(wt.path()).map(|commit| commit.commit),
            Some(COMMIT.to_owned())
        );
    }
}
