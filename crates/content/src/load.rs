//! Reading a content folder (`docs/spec/content/format.md` §1).
//!
//! ```text
//! <root>/content.toml      the format: `format = 1`
//! <root>/world.toml        the world settings
//! <root>/maps/*.toml       map documents, any number of [[map]] per file
//! <root>/portals/*.toml    portal documents, any number of [[portal]] per file
//! <root>/grids/<n>.bin     the grid of client map n, as the client stores it
//! ```
//!
//! Other entries of the root are not read; names starting with `.` are skipped. Loading a folder is
//! [`crate::prepare`] from nothing with every file of the folder.

use crate::prepare::prepare_as;
use crate::problem::{Location, Problem, Reason, Refused};
use crate::source::{ChangeSet, FORMAT_FILE, GRIDS_FOLDER, MAPS_FOLDER, PORTALS_FOLDER, WORLD_FILE};
use crate::version::{Content, ContentVersion};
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
    Ok(prepare_as(None, files, version)?.into_content())
}

/// Every file of a content folder, as a change set of writes (the folder's whole content): `content.toml`,
/// `world.toml`, and every file of `maps/`, `portals/` and `grids/` (also those of another kind: [`crate::prepare`]
/// refuses them). Its paths are relative to `root`, with `/`.
///
/// # Errors
///
/// [`Refused`] with every entry that could not be read (the root, a folder, a file), or that is not a file in a
/// content folder (a subfolder, a link, a name that is not UTF-8): a folder that cannot be read whole is not checked
/// further.
pub fn read_folder(root: &Path) -> Result<ChangeSet, Refused> {
    read_folder_with(root, &mut |path| fs::read(path).map(Arc::from))
}

/// [`read_folder`] with another way to get a file's bytes: `read` is given the path of each file the folder holds (in
/// the order [`read_folder`] reads them) and answers its bytes, or the error of reading it (`NotFound` for
/// `content.toml` or `world.toml`: the file is not there). The host's rescan uses it to read only the files whose
/// length or modification time changed, and the development watcher to look at every file's metadata
/// (`docs/spec/content/reload.md` §8): the folder's rules (which entries count, which are refused) stay here.
///
/// # Errors
///
/// As [`read_folder`]; an error of `read` is a [`Reason::Read`] problem of that file.
pub fn read_folder_with(
    root: &Path,
    read: &mut dyn FnMut(&Path) -> io::Result<Arc<[u8]>>,
) -> Result<ChangeSet, Refused> {
    let mut files = ChangeSet::new();
    let mut problems = Vec::new();
    if let Err(error) = fs::read_dir(root) {
        let problem = Problem::new(Location::file(root), Reason::Read(error.kind()));
        return Err(Refused::new(vec![problem]));
    }
    for file in [FORMAT_FILE, WORLD_FILE] {
        match read(&root.join(file)) {
            Ok(bytes) => {
                files.write(file, bytes);
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => problems.push(Problem::new(Location::file(file), Reason::Read(error.kind()))),
        }
    }
    for folder in [MAPS_FOLDER, PORTALS_FOLDER, GRIDS_FOLDER] {
        read_files(root, folder, read, &mut files, &mut problems);
    }
    if problems.is_empty() {
        Ok(files)
    } else {
        Err(Refused::new(problems))
    }
}

/// The files of a folder of the root, by name; hidden entries (a name starting with `.`) are skipped. A missing folder
/// has none.
fn read_files(
    root: &Path,
    folder: &str,
    read: &mut dyn FnMut(&Path) -> io::Result<Arc<[u8]>>,
    files: &mut ChangeSet,
    problems: &mut Vec<Problem>,
) {
    let entries = match fs::read_dir(root.join(folder)) {
        Ok(entries) => entries,
        Err(error) if error.kind() == io::ErrorKind::NotFound => return,
        Err(error) => {
            problems.push(Problem::new(Location::file(folder), Reason::Read(error.kind())));
            return;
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
    for (name, kind) in found {
        let shown = Path::new(folder).join(&name);
        let path = match name.to_str() {
            Some(name) => format!("{folder}/{name}"),
            None => {
                problems.push(Problem::new(Location::file(shown), Reason::UnexpectedFile));
                continue;
            }
        };
        match kind {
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
}
