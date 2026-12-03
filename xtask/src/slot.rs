//! Machine-wide build slots (plan §12): at most two builds compile at once on the agent machine, shared by every agent
//! worktree and the self-hosted runner. A slot is an exclusive `flock` on one of two files; the kernel drops it when
//! the process exits, also on a crash.

use std::fs::{File, OpenOptions};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

/// Shared slot files, created by the machine setup (root-owned, readable by everyone).
pub const SHARED_DIR: &str = "/var/lib/nosvibe/build-slots";
/// Number of slots, and the divisor for `CARGO_BUILD_JOBS`.
pub const SLOTS: usize = 2;
/// Set for child processes, so a nested `xtask` knows its parent already holds a slot.
pub const HELD_ENV: &str = "NOSVIBE_BUILD_SLOT";
/// How often a waiting process tries both slots again.
pub const POLL: Duration = Duration::from_millis(250);

/// A held slot; dropping it releases the lock.
#[derive(Debug)]
pub struct Slot {
    pub index: usize,
    _file: File,
}

static HELD: OnceLock<Slot> = OnceLock::new();

/// Takes a slot for the rest of the process, once: nested steps of the same process reuse it.
pub fn ensure() -> crate::Result<()> {
    if HELD.get().is_some() || std::env::var_os(HELD_ENV).is_some() {
        return Ok(());
    }
    let dir = slot_dir()?;
    let slot = match try_take(&dir)? {
        Some(slot) => slot,
        None => {
            println!(
                "xtask: both build slots in {} are taken; waiting for the first one to free up",
                dir.display()
            );
            take_first_free(&dir, POLL)?
        }
    };
    // A concurrent `ensure` cannot happen (xtask is single-threaded); if it did, the extra slot is simply dropped.
    let _ = HELD.set(slot);
    Ok(())
}

/// The index of the slot this process holds, if any.
pub fn held() -> Option<usize> {
    HELD.get().map(|slot| slot.index)
}

/// `CARGO_BUILD_JOBS` for child cargo processes: the caller's value, else available parallelism ÷ slots.
pub fn jobs() -> String {
    std::env::var("CARGO_BUILD_JOBS").unwrap_or_else(|_| {
        let threads = std::thread::available_parallelism().map_or(1, usize::from);
        (threads / SLOTS).max(1).to_string()
    })
}

/// The shared directory when both files exist, else `~/.cache/nosvibe/build-slots` (created on first use).
pub fn slot_dir() -> crate::Result<PathBuf> {
    let shared = Path::new(SHARED_DIR);
    if (0..SLOTS).all(|i| shared.join(i.to_string()).is_file()) {
        return Ok(shared.to_path_buf());
    }
    let home = std::env::var_os("HOME").ok_or("HOME is not set; cannot place the build slots")?;
    let dir = PathBuf::from(home).join(".cache/nosvibe/build-slots");
    std::fs::create_dir_all(&dir).map_err(|e| format!("creating {}: {e}", dir.display()))?;
    for i in 0..SLOTS {
        let path = dir.join(i.to_string());
        OpenOptions::new()
            .create(true)
            .append(true)
            .open(&path)
            .map_err(|e| format!("{}: {e}", path.display()))?;
    }
    Ok(dir)
}

/// Tries every slot in `dir` without blocking; `None` when all are taken.
pub fn try_take(dir: &Path) -> crate::Result<Option<Slot>> {
    for index in 0..SLOTS {
        let file = open(dir, index)?;
        match file.try_lock() {
            Ok(()) => return Ok(Some(Slot { index, _file: file })),
            Err(std::fs::TryLockError::WouldBlock) => {}
            Err(std::fs::TryLockError::Error(e)) => return Err(format!("locking build slot {index}: {e}")),
        }
    }
    Ok(None)
}

/// Waits for whichever slot in `dir` frees up first, trying all of them every `poll`. (A blocking `flock` can wait on
/// one file only, which would leave a waiter stuck behind a long build while the other slot is idle.)
pub fn take_first_free(dir: &Path, poll: Duration) -> crate::Result<Slot> {
    loop {
        if let Some(slot) = try_take(dir)? {
            return Ok(slot);
        }
        std::thread::sleep(poll);
    }
}

/// Read-only: the shared files belong to root, and `flock` does not need write access.
fn open(dir: &Path, index: usize) -> crate::Result<File> {
    let path = dir.join(index.to_string());
    File::open(&path).map_err(|e| format!("opening build slot {}: {e}", path.display()))
}
