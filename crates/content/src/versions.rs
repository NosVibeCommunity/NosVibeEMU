//! [`Versions`]: the versions a server keeps, its development overlay, the staged dry run and rollbacks
//! (`docs/spec/content/reload.md` §1, decision D43). The host's content service and the simulator share it; it reads
//! no clock and no file (the caller gives the time and the folder's files), so it is deterministic.

use crate::diff::Diff;
use crate::prepare::{Prepared, prepare};
use crate::problem::Refused;
use crate::source::ChangeSet;
use crate::version::{Content, ContentVersion};
use core::fmt;
use std::collections::VecDeque;
use std::sync::{Arc, Weak};

/// Where a version came from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Origin {
    /// The content the server started with.
    Start,
    /// `content.apply`: the folder rescanned, plus the overlay in development.
    Apply,
    /// The development watcher, after the folder changed.
    Watch,
    /// `content.rollback` to an earlier version.
    Rollback {
        /// The version brought back.
        to: ContentVersion,
    },
    /// A change made by a scenario or replayed from a recording.
    Scenario,
}

impl fmt::Display for Origin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Start => f.write_str("start"),
            Self::Apply => f.write_str("apply"),
            Self::Watch => f.write_str("watch"),
            Self::Rollback { to } => write!(f, "rollback to {to}"),
            Self::Scenario => f.write_str("scenario"),
        }
    }
}

/// The ID of a staged dry run: `content.apply plan=<id>` commits exactly what it showed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PlanId(u64);

impl PlanId {
    /// The plan of a number.
    #[must_use]
    pub const fn new(number: u64) -> Self {
        Self(number)
    }

    /// Its number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for PlanId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}

/// Why a staged plan or a prepared version cannot be committed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageError {
    /// No staged plan has this ID (another was staged since, or it was committed).
    Unknown(PlanId),
    /// It was prepared against another version than the current one (another number, or the same number of another
    /// store or another content): prepare it again.
    Stale {
        /// The version it was prepared against (none: from scratch).
        prepared_against: Option<ContentVersion>,
        /// The current version.
        current: ContentVersion,
    },
}

impl fmt::Display for StageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown(plan) => write!(f, "there is no staged plan {plan}"),
            Self::Stale {
                prepared_against: Some(against),
                current,
            } if against == current => write!(
                f,
                "prepared against another version {against} than the current one (another store's, or other \
                 content): plan again"
            ),
            Self::Stale {
                prepared_against: Some(against),
                current,
            } => write!(
                f,
                "prepared against version {against}, but the current version is {current}: plan again"
            ),
            Self::Stale {
                prepared_against: None,
                current,
            } => write!(f, "prepared from scratch, not against the current version {current}"),
        }
    }
}

impl std::error::Error for StageError {}

/// Why a rollback cannot be prepared.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RollbackError {
    /// The version is not kept (neither among the retained nor pinned).
    NotRetained(ContentVersion),
    /// The version's files are refused now (cannot happen for a version this build made).
    Refused(Refused),
}

impl fmt::Display for RollbackError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotRetained(version) => write!(f, "version {version} is not retained"),
            Self::Refused(refused) => write!(f, "{refused}"),
        }
    }
}

impl std::error::Error for RollbackError {}

/// A kept version.
#[derive(Debug)]
struct Kept {
    content: Arc<Content>,
    origin: Origin,
    at_ms: u64,
}

/// A version no longer retained, kept alive only by whoever pinned it.
#[derive(Debug)]
struct Released {
    version: ContentVersion,
    digest: u64,
    origin: Origin,
    at_ms: u64,
    content: Weak<Content>,
}

/// A version [`Versions`] knows ([`Versions::list`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct VersionInfo {
    /// Its number.
    pub version: ContentVersion,
    /// Its digest.
    pub digest: u64,
    /// Where it came from.
    pub origin: Origin,
    /// When it was committed, in the caller's milliseconds.
    pub at_ms: u64,
    /// Whether it is retained (the current one and the last ones); otherwise only pins keep it alive.
    pub retained: bool,
}

/// A committed version: the new current content, what changed and the files that changed it (what the shards and the
/// recorder are sent).
#[derive(Debug)]
pub struct Committed {
    /// The new current version.
    pub content: Arc<Content>,
    /// What changed from the previous one.
    pub diff: Diff,
    /// The files whose bytes changed.
    pub changes: ChangeSet,
}

/// The versions of the content a server keeps (decision D43): the current one and the last ones up to `retain`
/// (current included), plus every older one something still holds (a pin), reachable while it lives. Also the
/// development overlay (files layered over the folder until cleared) and the staged dry run.
#[derive(Debug)]
pub struct Versions {
    current: Kept,
    /// Newest first.
    retained: VecDeque<Kept>,
    released: Vec<Released>,
    retain: usize,
    overlay: ChangeSet,
    staged: Option<(PlanId, Prepared)>,
    next_plan: u64,
}

impl Versions {
    /// The default number of retained versions (`[content] retain`).
    pub const DEFAULT_RETAIN: usize = 8;

    /// The store of a first version, keeping at most `retain` versions (at least 1, the current one).
    #[must_use]
    pub fn new(first: Content, origin: Origin, at_ms: u64, retain: usize) -> Self {
        Self {
            current: Kept {
                content: Arc::new(first),
                origin,
                at_ms,
            },
            retained: VecDeque::new(),
            released: Vec::new(),
            retain: retain.max(1),
            overlay: ChangeSet::new(),
            staged: None,
            next_plan: 1,
        }
    }

    /// The current version.
    #[must_use]
    pub const fn current(&self) -> &Arc<Content> {
        &self.current.content
    }

    /// How many versions are retained at most, the current one included.
    #[must_use]
    pub const fn retain(&self) -> usize {
        self.retain
    }

    /// Keeps at most `retain` versions (at least 1) from now on.
    pub fn set_retain(&mut self, retain: usize) {
        self.retain = retain.max(1);
        self.trim();
    }

    /// Every version known, newest first: the retained ones, then the released ones still alive.
    #[must_use]
    pub fn list(&self) -> Vec<VersionInfo> {
        let kept = core::iter::once(&self.current)
            .chain(&self.retained)
            .map(|kept| VersionInfo {
                version: kept.content.version(),
                digest: kept.content.digest(),
                origin: kept.origin,
                at_ms: kept.at_ms,
                retained: true,
            });
        let released = self
            .released
            .iter()
            .rev()
            .filter(|released| released.content.strong_count() > 0)
            .map(|released| VersionInfo {
                version: released.version,
                digest: released.digest,
                origin: released.origin,
                at_ms: released.at_ms,
                retained: false,
            });
        kept.chain(released).collect()
    }

    /// A version, if it is retained or still pinned.
    #[must_use]
    pub fn get(&self, version: ContentVersion) -> Option<Arc<Content>> {
        core::iter::once(&self.current)
            .chain(&self.retained)
            .find(|kept| kept.content.version() == version)
            .map(|kept| Arc::clone(&kept.content))
            .or_else(|| {
                self.released
                    .iter()
                    .find(|released| released.version == version)
                    .and_then(|released| released.content.upgrade())
            })
    }

    /// The development overlay: files layered over the folder until cleared (a removal hides a folder file).
    #[must_use]
    pub const fn overlay(&self) -> &ChangeSet {
        &self.overlay
    }

    /// Lays `files` over the overlay (each replaces the overlay's change of its path). Applies nothing.
    pub fn add_overlay(&mut self, files: &ChangeSet) {
        self.overlay.layer(files);
    }

    /// Clears the overlay: the folder's files count again at the next apply.
    pub fn clear_overlay(&mut self) {
        self.overlay = ChangeSet::new();
    }

    /// What an apply changes: the folder's files (`folder`, every file it holds, as [`crate::read_folder`] gives
    /// them) with the overlay on top, against the current version's source.
    #[must_use]
    pub fn changes_from(&self, folder: &ChangeSet) -> ChangeSet {
        let mut wanted = folder.clone();
        wanted.layer(&self.overlay);
        wanted.relative_to(self.current.content.source())
    }

    /// Prepares a change set against the current version.
    ///
    /// # Errors
    ///
    /// As [`prepare`].
    pub fn prepare(&self, changes: ChangeSet) -> Result<Prepared, Refused> {
        prepare(&self.current.content, changes)
    }

    /// Prepares the return to an earlier version: the change set from the current version's files to `to`'s, then
    /// [`prepare`]; the result has a new number, `to`'s digest, and shares `to`'s tables.
    ///
    /// # Errors
    ///
    /// [`RollbackError::NotRetained`] when `to` is neither retained nor pinned.
    pub fn prepare_rollback(&self, to: ContentVersion) -> Result<Prepared, RollbackError> {
        let target = self.get(to).ok_or(RollbackError::NotRetained(to))?;
        let changes = ChangeSet::between(self.current.content.source(), target.source());
        let mut prepared = self.prepare(changes).map_err(RollbackError::Refused)?;
        prepared.share_tables_of(&target);
        Ok(prepared)
    }

    /// Keeps a dry run until it is committed or another replaces it.
    pub fn stage(&mut self, prepared: Prepared) -> PlanId {
        let plan = PlanId(self.next_plan);
        self.next_plan += 1;
        self.staged = Some((plan, prepared));
        plan
    }

    /// The staged dry run, while it was prepared against the current version.
    #[must_use]
    pub fn staged(&self) -> Option<(PlanId, &Prepared)> {
        self.staged
            .as_ref()
            .filter(|(_, prepared)| prepared.prepared_from(&self.current.content))
            .map(|(plan, prepared)| (*plan, prepared))
    }

    /// Takes the staged dry run `plan` to commit it.
    ///
    /// # Errors
    ///
    /// [`StageError::Unknown`] when no staged plan has this ID; [`StageError::Stale`] when it was prepared against
    /// another version (it is dropped).
    pub fn take_staged(&mut self, plan: PlanId) -> Result<Prepared, StageError> {
        match self.staged.take() {
            Some((staged, prepared)) if staged == plan => {
                self.check_base(&prepared)?;
                Ok(prepared)
            }
            other => {
                self.staged = other;
                Err(StageError::Unknown(plan))
            }
        }
    }

    /// Makes a prepared version the current one. The previous one is retained; the oldest retained one beyond
    /// [`Versions::retain`] is released (kept alive only by its pins); a staged plan against the previous version is
    /// dropped.
    ///
    /// # Errors
    ///
    /// [`StageError::Stale`] when it was not prepared against the current version: nothing changes.
    pub fn commit(&mut self, prepared: Prepared, origin: Origin, at_ms: u64) -> Result<Committed, StageError> {
        self.check_base(&prepared)?;
        let (content, diff, changes) = prepared.into_parts();
        let content = Arc::new(content);
        let previous = core::mem::replace(
            &mut self.current,
            Kept {
                content: Arc::clone(&content),
                origin,
                at_ms,
            },
        );
        self.retained.push_front(previous);
        self.trim();
        self.staged = None;
        Ok(Committed { content, diff, changes })
    }

    fn check_base(&self, prepared: &Prepared) -> Result<(), StageError> {
        let current = self.current.content.version();
        if prepared.prepared_from(&self.current.content) {
            Ok(())
        } else {
            Err(StageError::Stale {
                prepared_against: prepared.base(),
                current,
            })
        }
    }

    /// Releases the retained versions beyond `retain`, and forgets released ones nothing holds any more.
    fn trim(&mut self) {
        while self.retained.len() + 1 > self.retain {
            let Some(oldest) = self.retained.pop_back() else { break };
            self.released.push(Released {
                version: oldest.content.version(),
                digest: oldest.content.digest(),
                origin: oldest.origin,
                at_ms: oldest.at_ms,
                content: Arc::downgrade(&oldest.content),
            });
        }
        self.released.retain(|released| released.content.strong_count() > 0);
    }
}
