//! The host's content (`docs/spec/content/reload.md`): the versions it keeps (the current one is what the shards
//! run), the content service that changes them ([`service`]: one reload at a time, the commit across the shards, the
//! report; [`commands`]: `content.*`), where change sets come from ([`source`]: the folder rescan, the development
//! overlay, the folder's git commit; [`watch`]: the development watcher), and the change log ([`log`]).

pub(crate) mod commands;
pub(crate) mod log;
pub(crate) mod report;
pub(crate) mod service;
#[cfg(test)]
mod service_tests;
pub(crate) mod source;
pub(crate) mod watch;

pub(crate) use commands::register_content;
pub use log::DEFAULT_LOG;
pub use watch::DEFAULT_WATCH_MS;

use crate::config::ContentConfig;
use crate::runtime::Shared;
use content::{ChangeSet, Content, Origin, Versions};
use log::ChangeLog;
use service::{Asker, Ended, Reloading, Wanted};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, Weak};
use std::time::{Duration, SystemTime};
use watch::{QUIET, ReloadFn, WatchStatus, Watcher};

/// The content the host keeps: the versions (`content::Versions`: the current one, the retained ones, the overlay,
/// the staged dry run), its configuration, the service's lock, the watcher and the change log.
#[derive(Debug)]
pub(crate) struct ContentHost {
    versions: Mutex<Versions>,
    /// Where the content comes from and what is kept.
    pub(crate) config: ContentConfig,
    /// The change log.
    pub(crate) log: ChangeLog,
    /// One reload at a time: held from the change set to the report (`reload.md` §6). Commands that find it taken
    /// are refused as busy; the watcher waits for it.
    pub(crate) reloading: tokio::sync::Mutex<Reloading>,
    /// The files of the content the server started with: what a server without a folder (content built in code, a
    /// test) applies the overlay over.
    start_files: ChangeSet,
    /// The development watcher, while it runs.
    watcher: Mutex<Option<Watcher>>,
}

impl ContentHost {
    /// The host of the content the server started with.
    pub(crate) fn new(first: Arc<Content>, config: ContentConfig) -> Self {
        let mut start_files = ChangeSet::new();
        for (path, bytes) in first.source().files() {
            start_files.write(path, Arc::clone(bytes));
        }
        let versions = Versions::new(first, Origin::Start, unix_ms(), config.retain);
        let log = ChangeLog::new(config.log.clone());
        Self {
            versions: Mutex::new(versions),
            config,
            log,
            reloading: tokio::sync::Mutex::new(Reloading::default()),
            start_files,
            watcher: Mutex::new(None),
        }
    }

    /// The content the world runs now.
    pub(crate) fn current(&self) -> Arc<Content> {
        Arc::clone(self.versions().current())
    }

    /// The versions, locked. Nothing panics while holding the lock, and nothing waits on another lock or on I/O: a
    /// holder copies what it needs and lets go (a rollback copies its two versions out and is prepared without it).
    pub(crate) fn versions(&self) -> MutexGuard<'_, Versions> {
        self.versions.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The files of the content the server started with.
    pub(crate) const fn start_files(&self) -> &ChangeSet {
        &self.start_files
    }

    /// The watcher's state; `None` when it does not run.
    pub(crate) fn watcher(&self) -> Option<WatchStatus> {
        self.watcher
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .as_ref()
            .map(Watcher::status)
    }

    /// Stops the watcher, if it runs. A reload it asked for runs to its end in its own task.
    pub(crate) fn stop_watcher(&self) {
        let watcher = self.watcher.lock().unwrap_or_else(PoisonError::into_inner).take();
        drop(watcher);
    }
}

/// Starts the development watcher when `[content] watch` is on and there is a folder: its reloads are the service's
/// apply with origin `watch`, each in a task of its own (a reload the watcher's stop interrupts would leave the
/// service mid-way), waiting for the service's lock. It holds the runtime's state weakly: a dropped runtime stops it.
pub(crate) fn start_watcher(shared: &Arc<Shared>, tokio: &tokio::runtime::Handle) {
    let (true, Some(folder)) = (shared.content.config.watch, shared.content.config.folder.clone()) else {
        return;
    };
    let weak: Weak<Shared> = Arc::downgrade(shared);
    let spawner = tokio.clone();
    let reload: ReloadFn = Arc::new(move |quiet| {
        let weak = Weak::clone(&weak);
        let task = spawner.spawn(async move {
            let Some(shared) = weak.upgrade() else {
                return true;
            };
            let mut reloading = shared.content.reloading.lock().await;
            let asker = Asker {
                origin: Origin::Watch,
                caller: "watcher".into(),
            };
            // The folder as the quiet look saw it: looked at again now that the lock is taken (a manual reload may
            // have held it while a checkout started), and after the rescan.
            let wanted = Wanted::Folder {
                full: false,
                quiet: Some(quiet),
            };
            let (ended, answer) = service::reload(&shared, &mut reloading, wanted, &asker, false).await;
            match ended {
                Ended::Applied => {
                    tracing::info!(version = %answer["version"], "the watcher applied the folder's change");
                }
                Ended::Refused => tracing::warn!(reason = %answer["reason"], problems = %answer["problems"],
                    "the watcher's reload was refused: nothing changed"),
                Ended::Unchanged | Ended::Planned | Ended::Moved => {}
            }
            ended != Ended::Moved
        });
        Box::pin(async move { task.await.unwrap_or(true) })
    });
    let every = Duration::from_millis(shared.content.config.watch_ms.max(1).into());
    let watcher = Watcher::start(folder, every, QUIET, tokio, reload);
    *shared.content.watcher.lock().unwrap_or_else(PoisonError::into_inner) = Some(watcher);
}

/// Milliseconds since the Unix epoch: when a version was committed or a change logged (wall time, for people).
pub(crate) fn unix_ms() -> u64 {
    SystemTime::now()
        .duration_since(SystemTime::UNIX_EPOCH)
        .map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}
