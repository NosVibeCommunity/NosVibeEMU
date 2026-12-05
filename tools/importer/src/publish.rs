//! Replacing part of a content folder all or nothing (`docs/spec/content/import.md` §8, review of PR #11): the new
//! files are assembled beside the content with every file they do not replace, the result is checked as the server
//! would load it, and only then put in place, each step journaled. A step that fails undoes every step before it, in
//! reverse; the content's own files are deleted only once the whole replacement is in place.

use std::collections::BTreeMap;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

/// The folder a replacement is assembled and checked in: inside the content folder (one file system, so each step is
/// a rename), hidden (a load never reads it), removed afterwards.
pub const STAGING: &str = ".import-staging";

/// The folder the content's replaced files are moved to while a replacement is put in place: removed once it is all
/// in place or all undone, kept (with a message naming it) when undoing failed too.
pub const BACKUP: &str = ".import-backup";

/// Replaces part of `content` with `files` (relative path, bytes): each folder or file of `whole` is replaced whole (and
/// removed when `files` has nothing under it), every other file of `files` one by one, and the content's other files
/// stay. Nothing is replaced unless the result loads (`content::load`).
///
/// # Errors
///
/// A message when the result is refused or a write fails: the content is then as it was, or, when undoing failed too,
/// the message names the backup folder that holds what was replaced.
pub fn replace(content: &Path, files: &BTreeMap<String, Vec<u8>>, whole: &[&str]) -> Result<(), String> {
    let backup = content.join(BACKUP);
    if fs::symlink_metadata(&backup).is_ok() {
        return Err(format!(
            "{} holds the files an earlier import could not put back: move them back into {} (their paths are the \
             same), delete it, then run again",
            backup.display(),
            content.display()
        ));
    }
    let staging = content.join(STAGING);
    let result = stage(content, &staging, files, whole)
        .and_then(|()| {
            content::load(&staging)
                .map(drop)
                .map_err(|refused| format!("the result is refused, nothing replaced: {refused}"))
        })
        .and_then(|()| publish(content, &staging, &backup, files, whole));
    let _ = fs::remove_dir_all(&staging);
    result
}

/// Whether `path` is one of `whole` or under one of them.
fn under(path: &str, whole: &[&str]) -> bool {
    whole.iter().any(|owned| {
        path.strip_prefix(owned)
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
    })
}

/// Assembles the result in `staging`: every file of `content` not in `whole`, linked (a hard link, or a copy where
/// links are refused), then `files` written over them. A failure leaves `content` as it was.
fn stage(content: &Path, staging: &Path, files: &BTreeMap<String, Vec<u8>>, whole: &[&str]) -> Result<(), String> {
    let _ = fs::remove_dir_all(staging);
    fs::create_dir_all(staging).map_err(|error| format!("{}: {error}", staging.display()))?;
    link_retained(content, staging, Path::new(""), whole).map_err(|error| format!("{}: {error}", staging.display()))?;
    for (relative, bytes) in files {
        let path = staging.join(relative);
        if let Some(folder) = path.parent() {
            fs::create_dir_all(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
        }
        // A retained file is a link to the content's: unlink it first, so the write is the staging's own.
        if fs::symlink_metadata(&path).is_ok() {
            fs::remove_file(&path).map_err(|error| format!("{}: {error}", path.display()))?;
        }
        fs::write(&path, bytes).map_err(|error| format!("{}: {error}", path.display()))?;
    }
    Ok(())
}

/// Links every file under `top/relative` into `staging`, but `whole` and hidden entries (the repository's `.git`, the
/// staging and backup folders). A symbolic link is refused.
fn link_retained(top: &Path, staging: &Path, relative: &Path, whole: &[&str]) -> io::Result<()> {
    for entry in fs::read_dir(top.join(relative))? {
        let entry = entry?;
        let name = entry.file_name();
        if name.as_encoded_bytes().starts_with(b".") {
            continue;
        }
        let path = relative.join(&name);
        if under(&path.to_string_lossy().replace('\\', "/"), whole) {
            continue;
        }
        let kind = entry.file_type()?;
        // A link would carry the staging's writes into the folder it points at (a linked `upgrades/`, say), before
        // the result is checked: the importer does not follow links (review of PR #11).
        if kind.is_symlink() {
            return Err(io::Error::other(format!(
                "{} is a symbolic link: the importer replaces files only in real folders; replace the link with the \
                 folder it points at",
                top.join(&path).display()
            )));
        }
        if kind.is_dir() {
            fs::create_dir_all(staging.join(&path))?;
            link_retained(top, staging, &path, whole)?;
        } else if fs::hard_link(top.join(&path), staging.join(&path)).is_err() {
            fs::copy(top.join(&path), staging.join(&path))?;
        }
    }
    Ok(())
}

/// Puts the staged result in place: each replaced folder or file of the content moved to `backup`, then the staged
/// one moved in. On a failure every step done is undone in reverse.
fn publish(
    content: &Path,
    staging: &Path,
    backup: &Path,
    files: &BTreeMap<String, Vec<u8>>,
    whole: &[&str],
) -> Result<(), String> {
    let mut journal = Journal::default();
    let mut replace_one = |relative: &str, required: bool| -> Result<(), String> {
        let (target, staged) = (content.join(relative), staging.join(relative));
        if fs::symlink_metadata(&target).is_ok() {
            journal.rename(&target, &backup.join(relative))?;
        }
        if required || fs::symlink_metadata(&staged).is_ok() {
            journal.rename(&staged, &target)?;
        }
        Ok(())
    };
    let done = whole
        .iter()
        .try_for_each(|owned| replace_one(owned, false))
        .and_then(|()| {
            files
                .keys()
                .filter(|relative| !under(relative, whole))
                .try_for_each(|relative| replace_one(relative, true))
        });
    let Err(error) = done else {
        // Everything is in place: only now are the replaced files deleted.
        let _ = fs::remove_dir_all(backup);
        return Ok(());
    };
    match journal.undo() {
        Ok(()) => {
            let _ = fs::remove_dir_all(backup);
            Err(format!(
                "{error}; every replacement was undone, the content is as it was"
            ))
        }
        Err(failed) => Err(format!(
            "{error}; undoing it failed too ({}): what was replaced and not put back is in {}, under its path in {}: \
             move it back by hand",
            failed.join("; "),
            backup.display(),
            content.display()
        )),
    }
}

/// The steps a replacement did, in order.
#[derive(Debug, Default)]
struct Journal {
    steps: Vec<Step>,
}

#[derive(Debug)]
enum Step {
    /// A file or folder moved from the first path to the second.
    Moved(PathBuf, PathBuf),
    /// A folder created.
    Created(PathBuf),
}

impl Journal {
    /// Moves `from` to `to`, creating the folders `to` needs.
    fn rename(&mut self, from: &Path, to: &Path) -> Result<(), String> {
        if let Some(folder) = to.parent() {
            let missing: Vec<&Path> = folder
                .ancestors()
                .take_while(|folder| fs::symlink_metadata(folder).is_err())
                .collect();
            for folder in missing.into_iter().rev() {
                fs::create_dir(folder).map_err(|error| format!("{}: {error}", folder.display()))?;
                self.steps.push(Step::Created(folder.to_owned()));
            }
        }
        fs::rename(from, to).map_err(|error| format!("moving {} to {}: {error}", from.display(), to.display()))?;
        self.steps.push(Step::Moved(from.to_owned(), to.to_owned()));
        Ok(())
    }

    /// Undoes every step, the last first; a step that cannot be undone is listed and the others are still undone.
    fn undo(self) -> Result<(), Vec<String>> {
        let mut failed = Vec::new();
        for step in self.steps.into_iter().rev() {
            let result = match &step {
                Step::Moved(from, to) => fs::rename(to, from),
                Step::Created(folder) => fs::remove_dir(folder),
            };
            if let Err(error) = result {
                failed.push(match step {
                    Step::Moved(from, to) => format!("{} back to {}: {error}", to.display(), from.display()),
                    Step::Created(folder) => format!("{}: {error}", folder.display()),
                });
            }
        }
        if failed.is_empty() { Ok(()) } else { Err(failed) }
    }
}
