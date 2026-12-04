//! Replay of a recording made on a server (`docs/spec/toolkit/recorder.md`): the recorded shard is restored from the
//! recording's snapshot in the simulator's way (one thread, the recorded times as virtual time), fed the recorded
//! messages, and checked event by event against what the live shard sent. An in-game bug, recorded, becomes a
//! failing test.
//!
//! `scenario replay <file>` calls [`replay_file`] with the content the scenario runner was given.

use content::Content;
use game_api::{Registry, RegistryErrors};
use shard::Recording;
use shard::record::{FormatError, ReplayError, Replayed};
use std::fmt;
use std::path::Path;
use std::sync::Arc;

pub use shard::record::{Divergence, Event, event_text};

/// The systems a server runs, as the server registers them: `game`'s systems and the world's commands (a recording
/// holds the commands it was sent).
///
/// # Errors
/// [`RegistryErrors`] when the systems' registrations conflict.
pub fn server_registry() -> Result<Registry, RegistryErrors> {
    let mut builder = game::builder();
    builder.add(runtime::WORLD_COMMANDS, runtime::register_world_commands);
    builder.build()
}

/// Why a recording file did not replay.
#[derive(Debug)]
pub enum ReplayFileError {
    /// The file could not be read.
    Io(std::io::Error),
    /// The file is not a recording this build reads.
    Format(FormatError),
    /// The server's systems do not register (a bug in a system).
    Registry(RegistryErrors),
    /// The replay failed or differs from the recording.
    Replay(ReplayError),
}

impl fmt::Display for ReplayFileError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io(error) => write!(f, "reading the recording: {error}"),
            Self::Format(error) => error.fmt(f),
            Self::Registry(error) => write!(f, "registering the systems: {error}"),
            Self::Replay(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for ReplayFileError {}

impl ReplayFileError {
    /// Whether the replay ran and differed from the recording (rather than not running at all).
    #[must_use]
    pub const fn is_divergence(&self) -> bool {
        matches!(self, Self::Replay(shard::record::ReplayError::Diverged(_)))
    }
}

/// Replays `recording` with the server's systems on `content`.
///
/// # Errors
/// [`ReplayFileError::Registry`], [`ReplayFileError::Replay`] (a [`Divergence`] names the first differing event).
pub fn replay(recording: &Recording, content: Arc<Content>) -> Result<Replayed, ReplayFileError> {
    let registry = Arc::new(server_registry().map_err(ReplayFileError::Registry)?);
    shard::record::replay(recording, content, registry).map_err(ReplayFileError::Replay)
}

/// Reads the recording at `path` and replays it with the server's systems on `content` (what `scenario replay
/// <file>` runs).
///
/// # Errors
/// [`ReplayFileError`].
pub fn replay_file(path: &Path, content: Arc<Content>) -> Result<Replayed, ReplayFileError> {
    let text = std::fs::read_to_string(path).map_err(ReplayFileError::Io)?;
    let recording = Recording::from_text(&text).map_err(ReplayFileError::Format)?;
    replay(&recording, content)
}
