//! The development watcher (`docs/spec/content/reload.md` §8, decision D45): a task on the network runtime that looks
//! at the content folder's metadata every `[content] watch_ms` and asks for a reload once the folder stopped changing
//! for [`QUIET`].
//!
//! It polls (no dependency, no platform notification API): a look lists the folder as [`content::read_folder`] does
//! and reads each file's length and modification time, a few hundred `stat` calls on a blocking thread; a file is
//! read only when its length or time changed or its time is recent (the rescan's racy window), and its bytes' hash is
//! remembered ([`Looks`]). What the reload does (rescan, prepare, commit) is the content service's; the watcher only decides when.

use std::cell::RefCell;
use std::collections::BTreeMap;
use std::collections::hash_map::DefaultHasher;
use std::fs;
use std::future::Future;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, SystemTime};
use tokio::task::JoinHandle;
use tokio::time::Instant;

/// How long the folder must stay unchanged before the watcher asks for a reload: an editor saving several files, or
/// a `git checkout`, is one reload, not one per file.
pub(crate) const QUIET: Duration = Duration::from_millis(300);

/// The longest wait before a reload the world refused for now (a shard busy, the dry run not answered) is asked
/// again: the wait doubles from the look interval up to it.
pub(crate) const RETRY_MAX: Duration = Duration::from_secs(30);

/// The default `[content] watch_ms`.
pub const DEFAULT_WATCH_MS: u32 = 1000;

/// What the folder looked like: a hash of every content file's path, length, modification time and bytes (or of why
/// the folder could not be listed). Equal looks mean no file of the content changed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Look(u64);

/// What the looks remember of a file: its bytes' hash, read when its length or time changed, or while its time was
/// within the racy window of a look (two edits of the same length in one tick of the file system's clock keep the
/// time: only the bytes tell them apart, as for the rescan).
#[derive(Debug)]
struct Seen {
    len: u64,
    modified: Option<SystemTime>,
    racy: bool,
    bytes: u64,
}

/// The looks at one folder, shared by the watcher and the content service so both see the same [`Look`] for the same
/// files: a look reads only the files whose length or time changed (or that were racy), and a file is the same in
/// a look whether or not it was read, so a file growing old changes nothing.
#[derive(Debug, Default)]
pub(crate) struct Looks {
    seen: Mutex<BTreeMap<PathBuf, Seen>>,
}

impl Looks {
    /// Looks at the folder: blocking (a `stat` per file, and a read of each file changed or racy).
    pub(crate) fn look(&self, folder: &Path) -> Look {
        self.look_at(folder, SystemTime::now())
    }

    fn look_at(&self, folder: &Path, now: SystemTime) -> Look {
        let mut seen = self.seen.lock().unwrap_or_else(PoisonError::into_inner);
        let mut next = BTreeMap::new();
        let empty: Arc<[u8]> = Arc::from(&[][..]);
        // Every file, the grids no map uses included (the look reads no map, so it cannot tell them apart).
        let hasher = RefCell::new(DefaultHasher::new());
        let mut stat = |path: &Path| -> std::io::Result<()> {
            let meta = fs::metadata(path)?;
            let (len, modified) = (meta.len(), meta.modified().ok());
            let bytes = match seen.remove(path) {
                Some(earlier)
                    if !earlier.racy && modified.is_some() && earlier.modified == modified && earlier.len == len =>
                {
                    earlier.bytes
                }
                _ => {
                    let mut bytes = DefaultHasher::new();
                    fs::read(path)?.hash(&mut bytes);
                    bytes.finish()
                }
            };
            let racy = modified.is_none_or(|modified| super::source::is_racy(modified, now));
            next.insert(
                path.to_owned(),
                Seen {
                    len,
                    modified,
                    racy,
                    bytes,
                },
            );
            let mut hasher = hasher.borrow_mut();
            path.hash(&mut *hasher);
            len.hash(&mut *hasher);
            modified.hash(&mut *hasher);
            bytes.hash(&mut *hasher);
            Ok(())
        };
        let stat = RefCell::new(&mut stat);
        let listed = content::read_folder_with(
            folder,
            &content::ChangeSet::new(),
            None,
            &mut |path| (stat.borrow_mut())(path).map(|()| Arc::clone(&empty)),
            &mut |path| {
                // A grid that vanished between the listing and the look: hashed as missing.
                if (stat.borrow_mut())(path).is_err() {
                    path.hash(&mut *hasher.borrow_mut());
                }
            },
        );
        *seen = next;
        let mut hasher = hasher.into_inner();
        if let Err(refused) = listed {
            refused.to_string().hash(&mut hasher);
        }
        Look(hasher.finish())
    }
}

/// A look with nothing remembered (every file read).
#[cfg(test)]
pub(crate) fn look(folder: &Path) -> Look {
    Looks::default().look(folder)
}

/// What the watcher does after a look.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Next {
    /// Look again after this long.
    LookAfter(Duration),
    /// Ask for a reload now.
    Reload,
}

/// The rule that turns looks into reloads. Pure: the time is given.
#[derive(Debug)]
pub(crate) struct Quiet {
    every: Duration,
    quiet: Duration,
    /// The look the last reload was asked for; none before the first.
    settled: Option<Look>,
    /// A look that differs from `settled`, and when it was first seen.
    pending: Option<(Look, Instant)>,
    /// The wait before the next retry of a reload the world refused for now; zero after a reload that ended.
    backoff: Duration,
}

impl Quiet {
    /// Looks every `every`; asks for a reload once a change was seen unchanged for `quiet`. Before any reload every look
    /// is a change: the first reload brings in whatever changed between the server's start and the watcher's.
    pub(crate) const fn new(every: Duration, quiet: Duration) -> Self {
        Self {
            every,
            quiet,
            settled: None,
            pending: None,
            backoff: Duration::ZERO,
        }
    }

    /// What to do after seeing `look` at `now`.
    pub(crate) fn saw(&mut self, now: Instant, look: Look) -> Next {
        if self.settled == Some(look) {
            self.pending = None;
            return Next::LookAfter(self.every);
        }
        match self.pending {
            Some((pending, since)) if pending == look => {
                let waited = now.saturating_duration_since(since);
                if waited >= self.quiet {
                    Next::Reload
                } else {
                    Next::LookAfter(self.quiet - waited)
                }
            }
            _ => {
                self.pending = Some((look, now));
                Next::LookAfter(self.quiet)
            }
        }
    }

    /// The reload asked for `look` ended (applied, unchanged, or the content refused: a refused folder is not asked
    /// again until it changes).
    pub(crate) fn reloaded(&mut self, look: Look) {
        self.settled = Some(look);
        self.pending = None;
        self.backoff = Duration::ZERO;
    }

    /// The world refused the reload for now (not the content): the folder still counts as changed, so after the
    /// returned wait (doubling from the look interval up to [`RETRY_MAX`]) the watcher waits for quiet and asks again.
    pub(crate) fn refused_for_now(&mut self) -> Duration {
        self.pending = None;
        self.backoff = (self.backoff * 2).max(self.every).min(RETRY_MAX.max(self.every));
        self.backoff
    }

    /// The reload asked for found the folder changed since the quiet look: the wait starts again from the next look.
    pub(crate) fn moved(&mut self) {
        self.pending = None;
    }

    /// Whether a change is waiting for the folder to be quiet.
    pub(crate) const fn waiting(&self) -> bool {
        self.pending.is_some()
    }
}

/// How a reload the watcher asked for ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Reloaded {
    /// Applied, unchanged, or the content refused: not asked again until the folder changes.
    Ended,
    /// The folder changed since the quiet look: the watcher waits for quiet again.
    Moved,
    /// The world refused it for now (a shard busy or not answering, a stale candidate): asked again after a wait.
    Retry,
}

/// What the watcher asks for: a reload of the folder as the quiet look saw it (the content service's apply with
/// [`content::Origin::Watch`]); the watcher waits for it before it looks again. If the watcher stops meanwhile, the
/// future is dropped: what must finish runs in a task of its own.
pub(crate) type ReloadFn = Arc<dyn Fn(Look) -> Pin<Box<dyn Future<Output = Reloaded> + Send>> + Send + Sync>;

/// The watcher's state, for `content.status`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct WatchStatus {
    /// Looks taken.
    pub looks: u64,
    /// Reloads asked for.
    pub reloads: u64,
    /// A change waits for the folder to be quiet.
    pub waiting: bool,
    /// A reload asked for has not ended.
    pub reloading: bool,
}

/// The running watcher; it stops when dropped.
#[derive(Debug)]
pub(crate) struct Watcher {
    status: Arc<Mutex<WatchStatus>>,
    task: JoinHandle<()>,
}

impl Watcher {
    /// Starts watching `folder` every `every` on `tokio`, asking `reload` once the folder is quiet for `quiet`
    /// ([`QUIET`] in the server), looking through `looks` (the content service's). Its first look counts as a change
    /// (see [`Quiet::new`]).
    pub(crate) fn start(
        folder: PathBuf,
        looks: Arc<Looks>,
        every: Duration,
        quiet: Duration,
        tokio: &tokio::runtime::Handle,
        reload: ReloadFn,
    ) -> Self {
        let status = Arc::new(Mutex::new(WatchStatus::default()));
        let task = tokio.spawn(run(
            folder.clone(),
            looks,
            Quiet::new(every, quiet),
            Arc::clone(&status),
            reload,
        ));
        tracing::info!(folder = %folder.display(), every_ms = every.as_millis(), "watching the content folder");
        Self { status, task }
    }

    /// Its state now.
    pub(crate) fn status(&self) -> WatchStatus {
        self.status.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }
}

impl Drop for Watcher {
    fn drop(&mut self) {
        self.task.abort();
    }
}

/// The watcher's loop.
async fn run(folder: PathBuf, looks: Arc<Looks>, mut quiet: Quiet, status: Arc<Mutex<WatchStatus>>, reload: ReloadFn) {
    let folder: Arc<Path> = folder.into();
    let update = |change: &dyn Fn(&mut WatchStatus)| change(&mut status.lock().unwrap_or_else(PoisonError::into_inner));
    loop {
        let looked = {
            let (folder, looks) = (Arc::clone(&folder), Arc::clone(&looks));
            tokio::task::spawn_blocking(move || looks.look(&folder)).await
        };
        let next = match looked {
            Ok(seen) => {
                let next = quiet.saw(Instant::now(), seen);
                let waiting = quiet.waiting();
                update(&|status| {
                    status.looks += 1;
                    status.waiting = waiting;
                });
                match next {
                    Next::LookAfter(after) => after,
                    Next::Reload => {
                        tracing::info!(folder = %folder.display(), "the content folder changed: reloading");
                        update(&|status| {
                            status.reloads += 1;
                            status.reloading = true;
                        });
                        let after = match reload(seen).await {
                            Reloaded::Ended => {
                                quiet.reloaded(seen);
                                quiet.every
                            }
                            Reloaded::Moved => {
                                tracing::info!(folder = %folder.display(), "the content folder changed during the reload: waiting for it to be quiet");
                                quiet.moved();
                                quiet.every
                            }
                            Reloaded::Retry => quiet.refused_for_now(),
                        };
                        update(&|status| {
                            status.reloading = false;
                            status.waiting = false;
                        });
                        after
                    }
                }
            }
            Err(error) => {
                // The look panicked (it should not: every error is a look of its own); look again later.
                tracing::error!(%error, "the content watcher's look failed");
                quiet.every
            }
        };
        tokio::time::sleep(next).await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicU64, Ordering};

    const EVERY: Duration = Duration::from_millis(1000);

    fn at(start: Instant, ms: u64) -> Instant {
        start + Duration::from_millis(ms)
    }

    #[test]
    fn a_change_is_reloaded_once_it_stayed_the_same_for_the_quiet_time() {
        let start = Instant::now();
        let mut quiet = Quiet::new(EVERY, QUIET);
        let (a, b, c) = (Look(1), Look(2), Look(3));
        // The first look is a change: reloaded once quiet.
        assert_eq!(quiet.saw(at(start, 0), a), Next::LookAfter(QUIET));
        assert_eq!(quiet.saw(at(start, 300), a), Next::Reload);
        quiet.reloaded(a);
        assert_eq!(quiet.saw(at(start, 1300), a), Next::LookAfter(EVERY));
        // A change, then another before the quiet time: the wait starts again.
        assert_eq!(quiet.saw(at(start, 2300), b), Next::LookAfter(QUIET));
        assert_eq!(quiet.saw(at(start, 2600), c), Next::LookAfter(QUIET));
        // Seen again early (a late or early wake): wait out the rest.
        assert_eq!(
            quiet.saw(at(start, 2800), c),
            Next::LookAfter(Duration::from_millis(100))
        );
        assert!(quiet.waiting());
        assert_eq!(quiet.saw(at(start, 2900), c), Next::Reload);
        quiet.reloaded(c);
        assert!(!quiet.waiting());
        assert_eq!(quiet.saw(at(start, 3900), c), Next::LookAfter(EVERY));
    }

    /// A reload that found the folder changed since its quiet look waits for quiet again, then reloads.
    #[test]
    fn a_reload_that_found_the_folder_moved_waits_for_quiet_again() {
        let start = Instant::now();
        let mut quiet = Quiet::new(EVERY, QUIET);
        quiet.reloaded(Look(1));
        assert_eq!(quiet.saw(at(start, 0), Look(2)), Next::LookAfter(QUIET));
        assert_eq!(quiet.saw(at(start, 300), Look(2)), Next::Reload);
        quiet.moved();
        assert_eq!(quiet.saw(at(start, 1300), Look(3)), Next::LookAfter(QUIET));
        assert_eq!(quiet.saw(at(start, 1600), Look(3)), Next::Reload);
    }

    /// A reload the world refused for now (council P3B r2, W11) is asked again once the folder is quiet, after a wait
    /// that doubles from the look interval up to [`RETRY_MAX`]; one that ended resets the wait.
    #[test]
    fn a_reload_refused_for_now_is_asked_again_after_a_growing_wait() {
        let start = Instant::now();
        let mut quiet = Quiet::new(EVERY, QUIET);
        quiet.reloaded(Look(1));
        assert_eq!(quiet.saw(at(start, 0), Look(2)), Next::LookAfter(QUIET));
        assert_eq!(quiet.saw(at(start, 300), Look(2)), Next::Reload);
        assert_eq!(quiet.refused_for_now(), EVERY);
        // The same folder is still a change: quiet again, then reloaded again.
        assert_eq!(quiet.saw(at(start, 1300), Look(2)), Next::LookAfter(QUIET));
        assert_eq!(quiet.saw(at(start, 1600), Look(2)), Next::Reload);
        assert_eq!(quiet.refused_for_now(), EVERY * 2);
        let waits: Vec<_> = (0..6).map(|_| quiet.refused_for_now()).collect();
        assert_eq!(waits[2], EVERY * 16);
        assert_eq!(*waits.last().unwrap(), RETRY_MAX);
        quiet.reloaded(Look(2));
        assert_eq!(quiet.saw(at(start, 99_000), Look(2)), Next::LookAfter(EVERY));
        assert_eq!(quiet.refused_for_now(), EVERY);
    }

    #[test]
    fn a_change_undone_before_the_quiet_time_reloads_nothing() {
        let start = Instant::now();
        let mut quiet = Quiet::new(EVERY, QUIET);
        quiet.reloaded(Look(1));
        assert_eq!(quiet.saw(at(start, 0), Look(2)), Next::LookAfter(QUIET));
        assert_eq!(quiet.saw(at(start, 300), Look(1)), Next::LookAfter(EVERY));
        assert!(!quiet.waiting());
        // A new change starts its own wait.
        assert_eq!(quiet.saw(at(start, 1300), Look(2)), Next::LookAfter(QUIET));
        assert_eq!(quiet.saw(at(start, 1600), Look(2)), Next::Reload);
    }

    #[test]
    fn a_look_sees_lengths_times_additions_and_removals_but_not_other_files() {
        let root = std::env::temp_dir().join(format!("nosvibe-watch-look-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("maps")).unwrap();
        let write = |file: &str, text: &str| fs::write(root.join(file), text).unwrap();
        write("content.toml", "format = 1\n");
        write("maps/a.toml", "");
        let first = look(&root);
        assert_eq!(look(&root), first);
        write("README.md", "not content");
        fs::create_dir_all(root.join("drawings")).unwrap();
        write("drawings/1.txt", "..");
        write("maps/.a.toml.swp", "an editor's");
        assert_eq!(look(&root), first, "files that are not content are not looked at");
        write("maps/a.toml", "x");
        let longer = look(&root);
        assert_ne!(longer, first);
        let file = fs::File::options().write(true).open(root.join("maps/a.toml")).unwrap();
        file.set_modified(std::time::SystemTime::UNIX_EPOCH + Duration::from_secs(1))
            .unwrap();
        let older = look(&root);
        assert_ne!(older, longer);
        write("portals.toml", "");
        assert_eq!(look(&root), older, "not a content path");
        fs::create_dir_all(root.join("portals")).unwrap();
        write("portals/p.toml", "");
        let added = look(&root);
        assert_ne!(added, older);
        fs::remove_file(root.join("portals/p.toml")).unwrap();
        assert_eq!(look(&root), older);
        fs::create_dir_all(root.join("maps/sub")).unwrap();
        assert_ne!(look(&root), older, "a folder that is refused is a look of its own");
        let _ = fs::remove_dir_all(&root);
    }

    /// The review of PR #10 (a flaky CI run): an edit of the same length that keeps the modification time (two writes
    /// within one tick of the file system's clock) is seen while the file is recent.
    #[test]
    fn a_recent_edit_of_the_same_length_and_time_is_seen() {
        let root = std::env::temp_dir().join(format!("nosvibe-watch-racy-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("maps")).unwrap();
        fs::write(root.join("content.toml"), "format = 1\n").unwrap();
        let path = root.join("maps/a.toml");
        fs::write(&path, "x = 22").unwrap();
        let time = fs::metadata(&path).unwrap().modified().unwrap();
        let first = look(&root);
        fs::write(&path, "x = 21").unwrap();
        fs::File::options()
            .write(true)
            .open(&path)
            .unwrap()
            .set_modified(time)
            .unwrap();
        assert_ne!(look(&root), first, "the bytes tell the edits apart");
        let _ = fs::remove_dir_all(&root);
    }

    /// The review of PR #10: a file growing old (leaving the racy window) changes no look, so a rollback made after
    /// the watcher's reload is not undone by another reload of the same folder; an edit is still seen.
    #[test]
    fn a_file_growing_old_changes_no_look() {
        let root = std::env::temp_dir().join(format!("nosvibe-watch-old-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("maps")).unwrap();
        fs::write(root.join("content.toml"), "format = 1\n").unwrap();
        fs::write(root.join("maps/a.toml"), "x = 22").unwrap();
        let looks = Looks::default();
        let now = SystemTime::now();
        let recent = looks.look_at(&root, now);
        let later = now + Duration::from_secs(10);
        assert_eq!(looks.look_at(&root, later), recent, "older, the same files");
        assert_eq!(looks.look_at(&root, later), recent, "and remembered");
        assert_eq!(look(&root), recent, "a look that remembers nothing agrees");
        fs::write(root.join("maps/a.toml"), "x = 2").unwrap();
        assert_ne!(looks.look_at(&root, later), recent);
        let _ = fs::remove_dir_all(&root);
    }

    /// The task on a real folder and the real clock: its first look reloads, an edit reloads again.
    #[test]
    fn the_watcher_reloads_after_an_edit() {
        let root = std::env::temp_dir().join(format!("nosvibe-watch-task-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("maps")).unwrap();
        fs::write(root.join("content.toml"), "format = 1\n").unwrap();
        let tokio = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_time()
            .build()
            .unwrap();
        let reloads = Arc::new(AtomicU64::new(0));
        let counted = Arc::clone(&reloads);
        let reload: ReloadFn = Arc::new(move |_| {
            let counted = Arc::clone(&counted);
            Box::pin(async move {
                counted.fetch_add(1, Ordering::SeqCst);
                Reloaded::Ended
            })
        });
        let watcher = Watcher::start(
            root.clone(),
            Arc::default(),
            Duration::from_millis(10),
            Duration::from_millis(30),
            tokio.handle(),
            reload,
        );
        let wait_for = |count: u64| {
            let deadline = std::time::Instant::now() + Duration::from_secs(10);
            while reloads.load(Ordering::SeqCst) < count {
                assert!(std::time::Instant::now() < deadline, "no reload {count}");
                std::thread::sleep(Duration::from_millis(5));
            }
        };
        wait_for(1);
        fs::write(root.join("maps/a.toml"), "[[map]]\n").unwrap();
        wait_for(2);
        let status = watcher.status();
        assert!(status.reloads >= 2 && status.looks >= 4, "{status:?}");
        drop(watcher);
        drop(tokio);
        let _ = fs::remove_dir_all(&root);
    }
}
