//! Writing a shard's recording to its file (`docs/spec/toolkit/recorder.md`, "Commands and files").
//!
//! A recording is written whole or not at all: into a temporary file of the folder, flushed to the disk, then given
//! its name, which is never one already taken. A name taken (two stops in the same millisecond) gets a number.

use shard::Recording;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write as _};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The extension of a recording file.
pub(crate) const EXTENSION: &str = "nvrec";

/// How many numbered names are tried after the plain one before giving up.
const NAME_TRIES: u32 = 1000;

/// The file name of shard `shard`'s recording stopped at `unix_ms` (milliseconds since 1970, UTC): sortable by time,
/// one per shard; `n` above 0 numbers a name already taken.
pub(crate) fn file_name(shard: u16, unix_ms: u128, n: u32) -> String {
    if n == 0 {
        format!("recording-{unix_ms:015}-shard{shard}.{EXTENSION}")
    } else {
        format!("recording-{unix_ms:015}-shard{shard}-{n}.{EXTENSION}")
    }
}

/// Writes `recording` into `dir` (created when missing) under a new name; its path. On an error nothing is left
/// under a recording's name, and the caller still has the recording.
///
/// # Errors
/// The operating system's error, or [`io::ErrorKind::AlreadyExists`] when no free name was found.
pub(crate) fn write(dir: &Path, recording: &Recording) -> io::Result<PathBuf> {
    let unix_ms = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    write_at(dir, recording, unix_ms)
}

/// [`write`] at a given time (tests of names taken).
pub(crate) fn write_at(dir: &Path, recording: &Recording, unix_ms: u128) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let shard = recording.header.shard;
    let (temporary, file) = create_temporary(dir, shard, unix_ms)?;
    let written = fill(file, &recording.to_text()).and_then(|()| publish(&temporary, dir, shard, unix_ms));
    if written.is_err() {
        let _ = fs::remove_file(&temporary);
    }
    written
}

/// A new temporary file in `dir`, hidden and without the recordings' extension.
fn create_temporary(dir: &Path, shard: u16, unix_ms: u128) -> io::Result<(PathBuf, File)> {
    for n in 0..NAME_TRIES {
        let path = dir.join(format!(".{}.part", file_name(shard, unix_ms, n)));
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(file) => return Ok((path, file)),
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            Err(error) => return Err(error),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free temporary file name",
    ))
}

/// Writes `text` and waits until the disk has it.
fn fill(mut file: File, text: &str) -> io::Result<()> {
    file.write_all(text.as_bytes())?;
    file.sync_all()
}

/// Gives the complete `temporary` file the first free recording name; never replaces a file.
fn publish(temporary: &Path, dir: &Path, shard: u16, unix_ms: u128) -> io::Result<PathBuf> {
    for n in 0..NAME_TRIES {
        let path = dir.join(file_name(shard, unix_ms, n));
        // A hard link fails when the name is taken, so two writers never take the same name.
        match fs::hard_link(temporary, &path) {
            Ok(()) => {
                let _ = fs::remove_file(temporary);
                return Ok(path);
            }
            Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
            // A file system without hard links: a rename, onto a name nobody uses.
            Err(_) if fs::symlink_metadata(&path).is_err() => {
                fs::rename(temporary, &path)?;
                return Ok(path);
            }
            Err(_) => {}
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free recording file name",
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use shard::record::{ContentStamp, RecordingHeader, Snapshot};
    use world::GameTime;

    fn recording(shard: u16) -> Recording {
        Recording {
            header: RecordingHeader {
                content: ContentStamp {
                    version: 1,
                    maps: 0,
                    portals: 0,
                    grid_bytes: 0,
                    digest: 0,
                },
                shard,
                channels: Vec::new(),
                seed: 1,
                tick_ms: 100,
            },
            snapshot: Snapshot {
                now: GameTime::from_millis(0),
                rng: [1, 2, 3, 4],
                next_tick: None,
                instances: Vec::new(),
                players: Vec::new(),
                free_players: Vec::new(),
                free_instances: Vec::new(),
                timers: Vec::new(),
            },
            events: Vec::new(),
            truncated: false,
        }
    }

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("nosvibe-record-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        dir
    }

    /// Two stops in the same millisecond: the second gets a numbered name, the first file is untouched, and no
    /// temporary file is left.
    #[test]
    fn a_name_taken_gets_a_number_and_nothing_is_replaced() {
        let dir = scratch("taken");
        let first = write_at(&dir, &recording(1), 42).unwrap();
        let second = write_at(&dir, &recording(1), 42).unwrap();
        assert_eq!(first.file_name().unwrap(), "recording-000000000000042-shard1.nvrec");
        assert_eq!(second.file_name().unwrap(), "recording-000000000000042-shard1-1.nvrec");
        assert_eq!(fs::read_to_string(&first).unwrap(), recording(1).to_text());
        let mut names: Vec<String> = fs::read_dir(&dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().into_string().unwrap())
            .collect();
        names.sort();
        assert_eq!(names.len(), 2, "{names:?}");
        let _ = fs::remove_dir_all(dir);
    }

    /// A folder that cannot be made: an error, and nothing written.
    #[test]
    fn a_folder_that_cannot_be_made_is_an_error() {
        let dir = scratch("blocked");
        fs::create_dir_all(&dir).unwrap();
        let blocked = dir.join("file");
        fs::write(&blocked, "not a folder").unwrap();
        assert!(write_at(&blocked, &recording(0), 7).is_err());
        assert_eq!(fs::read_dir(&dir).unwrap().count(), 1);
        let _ = fs::remove_dir_all(dir);
    }
}
