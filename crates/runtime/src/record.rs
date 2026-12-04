//! Writing a shard's recording to its file (`docs/spec/toolkit/recorder.md`, "Files").

use shard::Recording;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// The extension of a recording file.
pub(crate) const EXTENSION: &str = "nvrec";

/// The file name of shard `shard`'s recording stopped at `unix_ms` (milliseconds since 1970, UTC): sortable by time,
/// one per shard.
pub(crate) fn file_name(shard: u16, unix_ms: u128) -> String {
    format!("recording-{unix_ms:015}-shard{shard}.{EXTENSION}")
}

/// Writes `recording` into `dir` (created when missing), under a new name; its path.
///
/// # Errors
/// The operating system's error.
pub(crate) fn write(dir: &Path, recording: &Recording) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_millis());
    let path = dir.join(file_name(recording.header.shard, now));
    // `create_new`: two stops in the same millisecond never overwrite each other's file.
    let mut file = std::fs::OpenOptions::new().write(true).create_new(true).open(&path)?;
    io::Write::write_all(&mut file, recording.to_text().as_bytes())?;
    Ok(path)
}
