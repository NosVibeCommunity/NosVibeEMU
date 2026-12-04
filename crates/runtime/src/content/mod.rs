//! The host's content (`docs/spec/content/reload.md`): the versions it keeps (the current one is what the shards
//! run), where change sets come from ([`source`]: the folder rescan, the development overlay, the folder's git
//! commit; [`watch`]: the development watcher), and the change log ([`log`]).

pub(crate) mod log;
pub(crate) mod source;
pub(crate) mod watch;

pub use log::DEFAULT_LOG;
pub use watch::DEFAULT_WATCH_MS;

use crate::config::ContentConfig;
use content::{Content, Origin, Versions};
use log::ChangeLog;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::SystemTime;

/// The content the host keeps: the versions (`content::Versions`: the current one, the retained ones, the overlay,
/// the staged dry run), its configuration and the change log.
#[derive(Debug)]
pub(crate) struct ContentHost {
    versions: Mutex<Versions>,
    /// Where the content comes from and what is kept.
    #[expect(dead_code, reason = "task 3.5's content service reads it (docs/plan/phase-3.md)")]
    pub(crate) config: ContentConfig,
    /// The change log.
    #[expect(dead_code, reason = "task 3.5's content service writes it (docs/plan/phase-3.md)")]
    pub(crate) log: ChangeLog,
}

impl ContentHost {
    /// The host of the content the server started with.
    pub(crate) fn new(first: Arc<Content>, config: ContentConfig) -> Self {
        let versions = Versions::new(first, Origin::Start, unix_ms(), config.retain);
        let log = ChangeLog::new(config.log.clone());
        Self {
            versions: Mutex::new(versions),
            config,
            log,
        }
    }

    /// The content the world runs now.
    pub(crate) fn current(&self) -> Arc<Content> {
        Arc::clone(self.versions().current())
    }

    /// The versions, locked. Nothing panics while holding the lock, and nothing waits on another lock or on I/O: a
    /// holder copies what it needs and lets go.
    pub(crate) fn versions(&self) -> MutexGuard<'_, Versions> {
        self.versions.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

/// Milliseconds since the Unix epoch: when a version was committed or a change logged (wall time, for people).
pub(crate) fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}
