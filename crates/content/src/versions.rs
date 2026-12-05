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
    /// The plan is still held elsewhere (a shard that has not answered its dry run yet): it stays staged.
    Held(PlanId),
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
            Self::Held(plan) => write!(f, "plan {plan} is still being shown to a shard; try again"),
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
    /// The development overlay the version was made with (what it holds over the folder).
    overlay: ChangeSet,
}

/// A version no longer retained, kept alive only by whoever pinned it.
#[derive(Debug)]
struct Released {
    version: ContentVersion,
    digest: u64,
    origin: Origin,
    at_ms: u64,
    content: Weak<Content>,
    overlay: ChangeSet,
}

/// A staged dry run: shared with the shards it is shown to, and the overlay it was made with.
#[derive(Debug)]
struct Staged {
    plan: PlanId,
    prepared: Arc<Prepared>,
    overlay: ChangeSet,
}

/// What a rollback is made from, copied out of [`Versions`] ([`Versions::rollback`]) so it can be prepared without
/// holding the store: the current version, the target and the overlay the target was made with.
#[derive(Debug)]
pub struct Rollback {
    current: Arc<Content>,
    target: Arc<Content>,
    overlay: ChangeSet,
}

impl Rollback {
    /// Prepares the return to the target: the change set from the current version's files to the target's, then
    /// [`prepare`]; the result has a new number, the target's digest, and shares the target's tables and files.
    ///
    /// # Errors
    ///
    /// [`RollbackError::Refused`] when the target's files are refused now (cannot happen for a version this build
    /// made).
    pub fn prepare(&self) -> Result<Prepared, RollbackError> {
        let changes = ChangeSet::between(self.current.source(), self.target.source());
        let mut prepared =
            crate::prepare::prepare_rollback(&self.current, changes, &self.target).map_err(RollbackError::Refused)?;
        prepared.share_tables_of(&self.target);
        Ok(prepared)
    }

    /// The overlay the target was made with: the one the rollback's version holds.
    #[must_use]
    pub const fn overlay(&self) -> &ChangeSet {
        &self.overlay
    }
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
/// development overlay (files layered over the folder until cleared: the one laid, and the one each version was made
/// with, apart) and the staged dry run.
#[derive(Debug)]
pub struct Versions {
    current: Kept,
    /// Newest first.
    retained: VecDeque<Kept>,
    released: Vec<Released>,
    retain: usize,
    overlay: ChangeSet,
    staged: Option<Staged>,
    next_plan: u64,
}

impl Versions {
    /// The default number of retained versions (`[content] retain`).
    pub const DEFAULT_RETAIN: usize = 8;

    /// The store of a first version, keeping at most `retain` versions (at least 1, the current one). The version may
    /// already be shared (the host hands the same `Arc` to its shards).
    #[must_use]
    pub fn new(first: impl Into<Arc<Content>>, origin: Origin, at_ms: u64, retain: usize) -> Self {
        Self {
            current: Kept {
                content: first.into(),
                origin,
                at_ms,
                overlay: ChangeSet::new(),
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

    /// The development overlay laid: files layered over the folder until cleared (a removal hides a folder file).
    /// The next apply applies it; until then the current version may hold another ([`Versions::applied_overlay`]).
    #[must_use]
    pub const fn overlay(&self) -> &ChangeSet {
        &self.overlay
    }

    /// The overlay the current version was made with: what a reload that only follows the folder (the watcher) keeps
    /// laid over it.
    #[must_use]
    pub const fn applied_overlay(&self) -> &ChangeSet {
        &self.current.overlay
    }

    /// An apply made with `overlay` found nothing to change: the current version's files are the folder's with
    /// `overlay` on top, so it holds that overlay from now on (a reload that only follows the folder keeps it, not
    /// the one the version was committed with).
    pub fn applied_unchanged(&mut self, overlay: ChangeSet) {
        self.current.overlay = overlay;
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
    /// them) with the overlay laid on top, against the current version's source.
    #[must_use]
    pub fn changes_from(&self, folder: &ChangeSet) -> ChangeSet {
        Self::changes_with(&self.current.content, folder, &self.overlay)
    }

    /// The change set from `current`'s source to `folder`'s files with `overlay` on top: what an apply of that
    /// overlay (laid, or the one applied) changes.
    #[must_use]
    pub fn changes_with(current: &Content, folder: &ChangeSet, overlay: &ChangeSet) -> ChangeSet {
        let mut wanted = folder.clone();
        wanted.layer(overlay);
        wanted.relative_to(current.source())
    }

    /// Prepares a change set against the current version.
    ///
    /// # Errors
    ///
    /// As [`prepare`].
    pub fn prepare(&self, changes: ChangeSet) -> Result<Prepared, Refused> {
        prepare(&self.current.content, changes)
    }

    /// What the return to an earlier version is made from, copied out (cheap: three `Arc`s), so the caller can
    /// prepare it ([`Rollback::prepare`]) without holding the store.
    ///
    /// # Errors
    ///
    /// [`RollbackError::NotRetained`] when `to` is neither retained nor pinned.
    pub fn rollback(&self, to: ContentVersion) -> Result<Rollback, RollbackError> {
        let target = self.get(to).ok_or(RollbackError::NotRetained(to))?;
        let overlay = core::iter::once(&self.current)
            .chain(&self.retained)
            .find(|kept| kept.content.version() == to)
            .map(|kept| kept.overlay.clone())
            .or_else(|| {
                self.released
                    .iter()
                    .find(|released| released.version == to)
                    .map(|released| released.overlay.clone())
            })
            .unwrap_or_default();
        Ok(Rollback {
            current: Arc::clone(&self.current.content),
            target,
            overlay,
        })
    }

    /// Prepares the return to an earlier version here ([`Versions::rollback`], then [`Rollback::prepare`]).
    ///
    /// # Errors
    ///
    /// As [`Versions::rollback`] and [`Rollback::prepare`].
    pub fn prepare_rollback(&self, to: ContentVersion) -> Result<Prepared, RollbackError> {
        self.rollback(to)?.prepare()
    }

    /// Keeps a dry run, made with `overlay`, until it is committed, dropped, or another replaces it. It is shared: the
    /// shards it is shown to hold it while they look at it.
    pub fn stage(&mut self, prepared: Arc<Prepared>, overlay: ChangeSet) -> PlanId {
        let plan = PlanId(self.next_plan);
        self.next_plan += 1;
        self.staged = Some(Staged {
            plan,
            prepared,
            overlay,
        });
        plan
    }

    /// The staged dry run, while it was prepared against the current version.
    #[must_use]
    pub fn staged(&self) -> Option<(PlanId, &Prepared)> {
        self.staged
            .as_ref()
            .filter(|staged| staged.prepared.prepared_from(&self.current.content))
            .map(|staged| (staged.plan, &*staged.prepared))
    }

    /// The staged dry run `plan`, shared, to show it again before it is committed; it stays staged.
    ///
    /// # Errors
    ///
    /// [`StageError::Unknown`] when no staged plan has this ID; [`StageError::Stale`] when it was prepared against
    /// another version (it is dropped).
    pub fn staged_plan(&mut self, plan: PlanId) -> Result<Arc<Prepared>, StageError> {
        let prepared = match &self.staged {
            Some(staged) if staged.plan == plan => Arc::clone(&staged.prepared),
            _ => return Err(StageError::Unknown(plan)),
        };
        if let Err(stale) = self.check_base(&prepared) {
            self.staged = None;
            return Err(stale);
        }
        Ok(prepared)
    }

    /// Drops the staged dry run, if any; whether there was one.
    pub fn drop_staged(&mut self) -> bool {
        self.staged.take().is_some()
    }

    /// Commits the staged dry run `plan` (with the overlay it was made with): it is taken only now, so a commit
    /// refused before this leaves it staged.
    ///
    /// # Errors
    ///
    /// [`StageError::Unknown`] when no staged plan has this ID; [`StageError::Stale`] when it was prepared against
    /// another version (it is dropped); [`StageError::Held`] when it is still shared (it stays staged). Nothing
    /// changes then.
    pub fn commit_staged(&mut self, plan: PlanId, origin: Origin, at_ms: u64) -> Result<Committed, StageError> {
        match &self.staged {
            Some(staged) if staged.plan == plan => {}
            _ => return Err(StageError::Unknown(plan)),
        }
        let Some(staged) = self.staged.take() else {
            return Err(StageError::Unknown(plan));
        };
        self.check_base(&staged.prepared)?;
        match Arc::try_unwrap(staged.prepared) {
            Ok(prepared) => self.commit(prepared, origin, at_ms, staged.overlay),
            Err(prepared) => {
                self.staged = Some(Staged { prepared, ..staged });
                Err(StageError::Held(plan))
            }
        }
    }

    /// Makes a prepared version, made with the development overlay `overlay` (empty when none), the current one. The
    /// previous one is retained; the oldest retained one beyond [`Versions::retain`] is released (kept alive only by
    /// its pins); the staged plan is dropped (it was prepared against the previous version).
    ///
    /// # Errors
    ///
    /// [`StageError::Stale`] when it was not prepared against the current version: nothing changes.
    pub fn commit(
        &mut self,
        prepared: Prepared,
        origin: Origin,
        at_ms: u64,
        overlay: ChangeSet,
    ) -> Result<Committed, StageError> {
        self.check_base(&prepared)?;
        let (content, diff, changes) = prepared.into_parts();
        let content = Arc::new(content);
        let previous = core::mem::replace(
            &mut self.current,
            Kept {
                content: Arc::clone(&content),
                origin,
                at_ms,
                overlay,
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
                overlay: oldest.overlay,
            });
        }
        self.released.retain(|released| released.content.strong_count() > 0);
    }
}
