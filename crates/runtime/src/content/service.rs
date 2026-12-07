//! The content service (`docs/spec/content/reload.md` §4, §6; decisions D39, D43, D44): one reload at a time, from
//! a change set to the report and the change log.
//!
//! ```text
//! change set ─► prepare ─────────► plan (dry run) ─────────► commit ────────────► settle ─────────► report
//!  rescan,      blocking thread    diff, impact per shard    under the global-    every shard's     and the
//!  rollback,                       (a task on each), saved   change lock, all     reconcile ran     change log
//!  staged plan                     references (database)     or none admitted     (10 s at most)
//! ```
//!
//! The service's lock ([`ServiceLock`]) is held from the change set to the report: a command that finds it taken is
//! refused as busy; the watcher waits for it. A refused reload or a dry run changes nothing: not the host's version,
//! not a shard, not the overlay. Once a commit is admitted, its settling and its change log line belong to a task of
//! the runtime that holds the lock (not to the caller, who may be cancelled), and the stop waits for it.

use super::log::{ChangeRecord, Outcome, Stages, origin_name, problems_json};
use super::report;
use super::source::{FolderScan, GitCommit, git_commit};
use super::unix_ms;
use super::watch::Look;
use crate::config::ContentWaits;
use crate::host::{CommitRun, Envelope};
use crate::hub::Answer;
use crate::runtime::{RuntimeError, Shared};
use content::{
    ChangeSet, Content, ContentVersion, Diff, Origin, PlanId, Prepared, Problem, RollbackError, StageError, Versions,
};
use ids::{ItemVnum, MapId};
use serde_json::{Map, Value, json};
use shard::{Commit, Impact, Inbound};
use std::future::Future;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};
use tokio::sync::{OwnedMutexGuard, oneshot};

/// What the service keeps between reloads, behind its lock.
#[derive(Debug, Default)]
pub(crate) struct Reloading {
    /// The folder rescan, with the bytes it read (none before the first rescan, or after one that panicked).
    scan: Option<FolderScan>,
}

/// The service's lock: one reload at a time (`reload.md` §6), and whether one runs, read without the lock.
#[derive(Debug, Default)]
pub(crate) struct ServiceLock {
    lock: Arc<tokio::sync::Mutex<Reloading>>,
    /// Set while a guard is held: `content.status` reads it, never the lock, so it cannot make an apply look busy.
    held: Arc<AtomicBool>,
}

impl ServiceLock {
    /// The lock if it is free now.
    pub(crate) fn try_take(&self) -> Option<ServiceGuard> {
        let guard = Arc::clone(&self.lock).try_lock_owned().ok()?;
        Some(ServiceGuard::new(guard, &self.held))
    }

    /// The lock, once it is free.
    pub(crate) async fn take(&self) -> ServiceGuard {
        let guard = Arc::clone(&self.lock).lock_owned().await;
        ServiceGuard::new(guard, &self.held)
    }

    /// Whether a reload runs (or its commit settles).
    pub(crate) fn running(&self) -> bool {
        self.held.load(Ordering::Acquire)
    }

    /// Waits until no reload runs, at most until `until`: whether none does.
    pub(crate) async fn idle(&self, until: tokio::time::Instant) -> bool {
        tokio::time::timeout_at(until, self.lock.lock()).await.is_ok()
    }
}

/// The service's lock, held; owned, so a commit's settling task keeps it after the caller is gone.
#[derive(Debug)]
pub(crate) struct ServiceGuard {
    reloading: OwnedMutexGuard<Reloading>,
    held: Arc<AtomicBool>,
}

impl ServiceGuard {
    fn new(reloading: OwnedMutexGuard<Reloading>, held: &Arc<AtomicBool>) -> Self {
        held.store(true, Ordering::Release);
        Self {
            reloading,
            held: Arc::clone(held),
        }
    }
}

impl Drop for ServiceGuard {
    fn drop(&mut self) {
        self.held.store(false, Ordering::Release);
    }
}

/// What a reload works from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wanted {
    /// The folder rescanned (every file read when `full`), with the overlay on top: the one laid, or for the
    /// watcher the one the current version was made with. `quiet` is the watcher's quiet look: the folder must still
    /// look so before and after the rescan, else nothing is read into a version (a checkout half-way).
    Folder { full: bool, quiet: Option<Look> },
    /// The staged dry run with this ID: exactly what it showed.
    Staged(PlanId),
    /// An earlier version, retained or pinned.
    Rollback(ContentVersion),
}

/// Who asked for a reload.
#[derive(Clone, Debug)]
pub(crate) struct Asker {
    /// Where the change comes from (the change log's `origin`).
    pub(crate) origin: Origin,
    /// Who: `operator`, a player's name, `watcher`.
    pub(crate) caller: String,
}

/// What a reload ended in; its answer says the rest.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// Committed.
    Applied,
    /// Shown, and staged when every shard answered (a dry run).
    Planned,
    /// No file to change: nothing happened, and nothing is logged.
    Unchanged,
    /// Refused: nothing changed. `content` when the content itself was refused (its problems are listed); otherwise
    /// the world refused it for now (a shard busy or not answering, the world stopping, a stale candidate).
    Refused { content: bool },
    /// The folder changed since the watcher's quiet look: nothing was read into a version, nothing is logged; the
    /// watcher waits for quiet again.
    Moved,
}

/// A refusal before anything changed: why, and the content's problems when it was the content.
#[derive(Debug)]
struct Refusal {
    reason: String,
    problems: Vec<Problem>,
    /// The content itself was refused (not the world, for now).
    content: bool,
}

impl Refusal {
    /// A refusal of the world, for now: nothing about the content.
    fn because(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            problems: Vec::new(),
            content: false,
        }
    }

    /// The content is refused, with its problems.
    fn content(reason: &str, problems: &[Problem]) -> Self {
        Self {
            reason: reason.into(),
            problems: problems.to_vec(),
            content: true,
        }
    }
}

/// A shard's answer to the dry run.
#[derive(Debug)]
enum ShardImpact {
    Answered(Impact),
    Busy,
    Gone,
    /// Not within the dry run's wait.
    Unanswered,
}

/// How a shard took a commit.
#[derive(Debug)]
enum Settled {
    /// It ran the commit's reconcile work and flushed (or, stopped, ignored the commit: its report is not this one's).
    Ran(CommitRun),
    /// It ended or was poisoned first, or its thread had ended when the commit was sent.
    Gone,
    /// Not within the settling's wait: its work goes on.
    Unsettled,
}

/// What a commit commits: a version prepared now, with the overlay it was made with, or the staged plan (taken only
/// once the commit is admitted, so a refusal leaves it staged).
#[derive(Debug)]
pub(crate) enum Candidate {
    Prepared(Arc<Prepared>, ChangeSet),
    Staged(PlanId),
}

/// A commit sent to every shard: the new version, what changed, the files that changed it, and each shard's
/// completion.
pub(crate) struct CommitSent {
    pub(crate) content: Arc<Content>,
    pub(crate) diff: Arc<Diff>,
    pub(crate) changes: ChangeSet,
    /// When the last shard was sent it.
    pub(crate) sent: Instant,
    /// Per shard, its completion; `None` when its thread had ended.
    pub(crate) done: Vec<Option<oneshot::Receiver<CommitRun>>>,
}

/// Why a commit was not sent: nothing changed.
#[derive(Debug)]
pub(crate) enum CommitRefused {
    /// A shard has no room in its inbox.
    Busy,
    /// The runtime stops.
    Stopping,
    /// The version was prepared against another than the current one, or the plan is not staged (any more).
    Stale(StageError),
    /// The candidate is still shared (a shard holds its dry run).
    Held,
}

impl Shared {
    /// Commits a candidate to the world (D39): under the lock clock changes and the stop take, the stop and the
    /// version checked, a place in every running shard's inbox (all or none), the candidate taken and the host's
    /// version switched, then every shard sent the commit, so commits, clock changes and the stop reach every shard in
    /// one order. Once sent it cannot fail: a shard that ended or is poisoned is reported `gone`.
    ///
    /// # Errors
    /// [`CommitRefused`], with the candidate given back: nothing changed, neither the host's version, nor a shard, nor
    /// the staged plan.
    pub(crate) fn commit_content(
        &self,
        candidate: Candidate,
        origin: Origin,
        at_ms: u64,
    ) -> Result<CommitSent, (CommitRefused, Option<Candidate>)> {
        let _changing = self.global_change();
        if self.hub.stopping() {
            return Err((CommitRefused::Stopping, Some(candidate)));
        }
        // Only commits change the version, under this lock: checked now, it holds until the commit below.
        let stale = {
            let mut versions = self.content.versions();
            match &candidate {
                Candidate::Prepared(prepared, _) => {
                    let current = versions.current().version();
                    (prepared.base() != Some(current)).then_some(StageError::Stale {
                        prepared_against: prepared.base(),
                        current,
                    })
                }
                Candidate::Staged(plan) => versions.staged_plan(*plan).err(),
            }
        };
        if let Some(stale) = stale {
            return Err((CommitRefused::Stale(stale), Some(candidate)));
        }
        if self.admit_changes().is_err() {
            return Err((CommitRefused::Busy, Some(candidate)));
        }
        let committed = {
            let mut versions = self.content.versions();
            match candidate {
                Candidate::Prepared(prepared, overlay) => match Arc::try_unwrap(prepared) {
                    Ok(prepared) => versions.commit(prepared, origin, at_ms, overlay).map_err(|stale| {
                        // Checked above: cannot happen.
                        (CommitRefused::Stale(stale), None)
                    }),
                    Err(prepared) => Err((CommitRefused::Held, Some(Candidate::Prepared(prepared, overlay)))),
                },
                Candidate::Staged(plan) => versions
                    .commit_staged(plan, origin, at_ms)
                    .map_err(|error| match error {
                        StageError::Held(_) => (CommitRefused::Held, Some(Candidate::Staged(plan))),
                        other => (CommitRefused::Stale(other), Some(Candidate::Staged(plan))),
                    }),
            }
        };
        let committed = match committed {
            Ok(committed) => committed,
            Err((refused, candidate)) => {
                self.release_changes(self.hub.shards.len());
                return Err((refused, candidate));
            }
        };
        let diff = Arc::new(committed.diff);
        let mut done = Vec::with_capacity(self.hub.shards.len());
        for (index, link) in self.hub.shards.iter().enumerate() {
            if !Self::woken(link) {
                done.push(None);
                continue;
            }
            let (sender, receiver) = oneshot::channel();
            let envelope = Envelope::Content {
                commit: Commit {
                    content: Arc::clone(&committed.content),
                    diff: Arc::clone(&diff),
                },
                done: Some(sender),
            };
            if link.inbox.send(envelope).is_err() {
                link.release_place();
                tracing::warn!(shard = index, "the shard ended before the commit reached it");
                done.push(None);
            } else {
                done.push(Some(receiver));
            }
        }
        Ok(CommitSent {
            content: committed.content,
            diff,
            changes: committed.changes,
            sent: Instant::now(),
            done,
        })
    }
}

/// Runs one reload under the service's lock `service`: the change set `wanted` names, prepared against the current
/// version, the dry run, and unless `dry_run` the commit, its settling, the report and the change log's line. Once
/// the commit is admitted, the rest runs in a task of the runtime that keeps the lock until the line is logged: a
/// caller dropped meanwhile (a command cancelled by the stop) loses the answer, never the line.
pub(crate) async fn reload(
    shared: &Arc<Shared>,
    mut service: ServiceGuard,
    wanted: Wanted,
    asker: &Asker,
    dry_run: bool,
) -> (Ended, Value) {
    let reloading = &mut *service.reloading;
    let waits = shared.content.config.waits;
    let previous = shared.content.current().version();
    let folder_commit = folder_commit(shared).await;
    let mut stages = Stages::default();
    let run = Run {
        shared,
        asker,
        previous,
        commit: folder_commit.as_ref(),
        dry_run,
    };
    // 1. The candidate: the version prepared, shared with the shards that are shown it, and the overlay it holds; or
    // the staged plan's.
    let (prepared, staged, overlay) = match wanted {
        Wanted::Folder { full, quiet } => {
            let started = Instant::now();
            // A reload the watcher asked for follows the folder only: it keeps the overlay the current version holds,
            // never one laid since and not applied (D45; `content.apply` applies that one).
            let overlay = {
                let versions = shared.content.versions();
                if asker.origin == Origin::Watch {
                    versions.applied_overlay().clone()
                } else {
                    versions.overlay().clone()
                }
            };
            let files = match read_folder(shared, reloading, full, &overlay, quiet).await {
                Ok(Some(files)) => files,
                Ok(None) => return run.moved(),
                Err(refusal) => return run.refused(refusal, &ChangeSet::new(), None, stages),
            };
            if shared.content.config.folder.is_some() {
                stages.read = Some(started.elapsed());
            }
            let current = shared.content.current();
            let changes = Versions::changes_with(&current, &files, &overlay);
            if changes.is_empty() {
                return run.unchanged(Some(overlay));
            }
            let logged = changes.clone();
            match tokio::task::spawn_blocking(move || content::prepare(&current, changes)).await {
                Ok(Ok(prepared)) => (Arc::new(prepared), None, overlay),
                Ok(Err(refused)) => {
                    let refusal = Refusal::content("the content is refused", refused.problems());
                    return run.refused(refusal, &logged, None, stages);
                }
                Err(_) => {
                    let refusal = Refusal::because("preparing the content failed (a bug: see the log)");
                    return run.refused(refusal, &logged, None, stages);
                }
            }
        }
        Wanted::Staged(plan) => {
            let shown = shared.content.versions().staged_plan(plan);
            match shown {
                Ok(prepared) => (prepared, Some(plan), ChangeSet::new()),
                Err(error) => {
                    return run.refused(Refusal::because(error.to_string()), &ChangeSet::new(), None, stages);
                }
            }
        }
        Wanted::Rollback(to) => {
            // The versions' lock is held only to copy the current version and the target out; the rollback is
            // prepared without it, on a blocking thread (`Rollback` shares the target's tables).
            let rollback = shared.content.versions().rollback(to);
            let rollback = match rollback {
                Ok(rollback) => rollback,
                Err(RollbackError::NotRetained(version)) => {
                    let refusal = Refusal::because(format!(
                        "version {version} is not retained: content.status lists those that are"
                    ));
                    return run.refused(refusal, &ChangeSet::new(), None, stages);
                }
                Err(RollbackError::Refused(refused)) => {
                    let refusal = Refusal::content("the version's files are refused", refused.problems());
                    return run.refused(refusal, &ChangeSet::new(), None, stages);
                }
            };
            match tokio::task::spawn_blocking(move || (rollback.prepare(), rollback)).await {
                Ok((Ok(prepared), rollback)) => (Arc::new(prepared), None, rollback.overlay().clone()),
                Ok((Err(error), _)) => {
                    let problems = match error {
                        RollbackError::Refused(refused) => refused.problems().to_vec(),
                        RollbackError::NotRetained(_) => Vec::new(),
                    };
                    let refusal = Refusal::content("the version's files are refused", &problems);
                    return run.refused(refusal, &ChangeSet::new(), None, stages);
                }
                Err(_) => {
                    let refusal = Refusal::because("preparing the rollback failed (a bug: see the log)");
                    return run.refused(refusal, &ChangeSet::new(), None, stages);
                }
            }
        }
    };
    if prepared.changes().is_empty() {
        return run.unchanged(staged.is_none().then_some(overlay));
    }
    let timings = prepared.timings();
    stages.parse = Some(timings.parse);
    stages.validate = Some(timings.validate);
    stages.diff = Some(timings.diff);

    // 2. The dry run.
    let started = Instant::now();
    let impacts = impacts(shared, &prepared, waits.impact).await;
    let saved = saved_references(shared, prepared.diff(), waits.saved).await;
    stages.plan = Some(started.elapsed());
    let mut answer = Map::new();
    answer.insert("version".into(), json!(prepared.content().version().get()));
    answer.insert("previous".into(), json!(previous.get()));
    answer.insert("digest".into(), json!(hex(prepared.content().digest())));
    insert_origin(&mut answer, asker);
    answer.insert("files".into(), report::files(prepared.changes()));
    answer.insert("diff".into(), report::diff(prepared.diff()));
    answer.insert("readers".into(), report::readers(&shared.registry, prepared.diff()));
    answer.insert("impact".into(), impacts_json(&impacts));
    let mut warnings = Vec::new();
    answer.insert("saved".into(), saved_json(&saved, &mut warnings));
    // Removed item definitions (D67): their instances stay inert; production refuses a removal with instances saved or
    // live in a shard, or whose instances could not be counted (a shard that did not answer, a store that failed).
    let removed_items = prepared.diff().item_stats().removed();
    let saved_items = saved_items(shared, removed_items, waits.saved).await;
    if let Err(error) = &saved_items {
        warnings.push(format!(
            "the saved instances of the removed items could not be counted: {error}"
        ));
    }
    let live_items = live_items_of(&impacts, removed_items);
    let counted = saved_items
        .as_deref()
        .ok()
        .zip(live_items.as_deref())
        .map(|(saved, live)| [saved, live].concat());
    let removal = content::removal::item_removal(removed_items, counted.as_deref(), shared.content.config.production);
    if !removed_items.is_empty() {
        let count = |counts: Option<&[(ItemVnum, u64)]>, item: &ItemVnum| {
            counts.map(|counts| {
                counts
                    .iter()
                    .filter(|(vnum, _)| vnum == item)
                    .map(|&(_, count)| count)
                    .sum::<u64>()
            })
        };
        answer.insert(
            "removed_items".into(),
            removed_items
                .iter()
                .map(|item| {
                    json!({
                        "item": item.get(),
                        "saved": count(saved_items.as_deref().ok(), item),
                        "live": count(live_items.as_deref(), item),
                    })
                })
                .collect(),
        );
    }
    warnings.extend(removal.warnings);
    if dry_run && let Some(reason) = &removal.refused {
        warnings.push(format!("an apply of this plan would be refused: {reason}"));
    }
    let not_shown = impacts
        .iter()
        .filter(|impact| !matches!(impact, ShardImpact::Answered(_)))
        .count();
    if not_shown > 0 {
        warnings.push(format!(
            "{not_shown} shard(s) did not answer the dry run: what the change touches there is not shown"
        ));
    }
    // What the shards' answers say decides, not who still holds the candidate (D54): a shard that did not answer in
    // time may answer later, the change it was not shown is not committed nor staged.
    let unanswered = impacts.iter().any(|impact| matches!(impact, ShardImpact::Unanswered));

    if dry_run {
        let plan = if unanswered {
            warnings.push("the plan is not staged: a shard did not answer its dry run in time; plan again".into());
            None
        } else {
            Some(shared.content.versions().stage(prepared, overlay))
        };
        answer.insert("result".into(), json!("planned"));
        answer.insert("plan".into(), json!(plan.map(PlanId::get)));
        answer.insert("warnings".into(), json!(warnings));
        answer.insert("timings_us".into(), timings_json(&stages, &[]));
        return (Ended::Planned, Value::Object(answer));
    }
    if unanswered {
        let refusal = Refusal::because("a shard did not answer the dry run in time: nothing changed; try again");
        return run.refused(refusal, prepared.changes(), Some(prepared.diff()), stages);
    }
    if let Some(reason) = removal.refused {
        return run.refused(
            Refusal::because(reason),
            prepared.changes(),
            Some(prepared.diff()),
            stages,
        );
    }
    // The count again at the commit boundary: an instance made in a shard, or a save written, while the dry run ran
    // is counted, so the refusal holds at the commit and not only at the dry run (council P4B, Y2). Every shard stops
    // making the removed items first, until the commit or its refusal reaches it (PR #12 P3): none is made between
    // the count and the commit. Dropped before the commit is sent (refused, or this reload abandoned), the block is
    // lifted. The block and the count are queued in every shard now, before anything is awaited (Q1).
    let block = if shared.content.config.production && !removed_items.is_empty() {
        let (block, counts) = ItemBlock::set(shared, removed_items, waits);
        if let Some(reason) = removal_at_commit(shared, &block, counts, removed_items, waits).await {
            return run.refused(
                Refusal::because(reason),
                prepared.changes(),
                Some(prepared.diff()),
                stages,
            );
        }
        Some(block)
    } else {
        None
    };

    // 3. The commit. A staged plan is taken only once the commit is admitted: a refusal leaves it staged.
    let candidate = match staged {
        Some(plan) => {
            let changes = prepared.changes().clone();
            drop(prepared);
            (Candidate::Staged(plan), changes)
        }
        None => {
            let changes = prepared.changes().clone();
            (Candidate::Prepared(prepared, overlay), changes)
        }
    };
    let (candidate, changes) = candidate;
    let sent = match shared.commit_content(candidate, asker.origin, unix_ms()) {
        Ok(sent) => sent,
        Err((refused, candidate)) => {
            let reason = match refused {
                CommitRefused::Busy => "a shard is busy: nothing changed; try again".to_owned(),
                CommitRefused::Stopping => "the world stops: nothing changed".to_owned(),
                CommitRefused::Held => "a shard still looks at the dry run: nothing changed; try again".to_owned(),
                CommitRefused::Stale(error) => error.to_string(),
            };
            // The refusal names what was shown: the candidate, or the plan still staged.
            let shown = match candidate {
                Some(Candidate::Prepared(prepared, _)) => Some(prepared),
                Some(Candidate::Staged(plan)) => shared.content.versions().staged_plan(plan).ok(),
                None => None,
            };
            let diff = shown.as_deref().map(Prepared::diff);
            return run.refused(Refusal::because(reason), &changes, diff, stages);
        }
    };
    if let Some(block) = block {
        block.committed();
    }
    if let Some(scan) = &mut reloading.scan {
        // The next rescan compares the folder with the new version's bytes by pointer.
        scan.share(sent.content.source());
    }
    tracing::info!(version = %sent.content.version(), %previous, origin = %asker.origin, caller = %asker.caller,
        diff = %sent.diff, "content committed");

    // 4. Settling and the log's line. Awaited here (no task is started on the way: the shards take the commit now),
    // but a caller dropped from here on hands the rest to a task of the runtime ([`Settling`]'s drop).
    let shards = sent.done.len();
    let mut settling = Settling(Some(SettlingState {
        shared: Arc::clone(shared),
        service: Some(service),
        settled: (0..shards).map(|_| None).collect(),
        sent,
        answer,
        warnings,
        stages,
        previous,
        asker: asker.clone(),
        commit: folder_commit,
        wait: waits.settle,
        reindexed: false,
    }));
    settling.run().await
}

/// A commit sent, from its settling to the report and the change log's line (D44): the line is logged whatever
/// happens to the caller. Dropped before the line is logged (its caller cancelled: the stop cancels the MCP handler
/// that waits for a slow shard), it hands what is left to a task of the runtime, which keeps the service's lock until
/// the line is logged; the stop waits for that lock before the log's last flush.
struct Settling(Option<SettlingState>);

struct SettlingState {
    shared: Arc<Shared>,
    /// Held until the line is logged, then let go (`None`).
    service: Option<ServiceGuard>,
    sent: CommitSent,
    /// Each shard's settling, as it is read.
    settled: Vec<Option<Settled>>,
    answer: Map<String, Value>,
    warnings: Vec<String>,
    stages: Stages,
    previous: ContentVersion,
    asker: Asker,
    commit: Option<GitCommit>,
    wait: Duration,
    /// Whether the realm was given the version to reindex the bazaar with.
    reindexed: bool,
}

impl Settling {
    async fn run(&mut self) -> (Ended, Value) {
        let state = self.0.as_mut().expect("a settling runs once");
        state.settle().await;
        state.report()
    }
}

impl Drop for Settling {
    fn drop(&mut self) {
        let Some(mut state) = self.0.take() else {
            return;
        };
        if state.service.is_none() {
            return;
        }
        // The caller went away before the line was logged: the rest runs on its own.
        if let Ok(runtime) = tokio::runtime::Handle::try_current() {
            runtime.spawn(async move {
                state.settle().await;
                let _ = state.report();
            });
        } else {
            tracing::error!("a commit's settling was dropped outside the runtime: its change log line is lost");
        }
    }
}

impl SettlingState {
    /// Waits for every shard's completion of the commit, at most until `wait` after it was sent. A completion is
    /// judged by when the shard made it, so one made after the deadline is `unsettled` whichever order they are read
    /// in (W3).
    async fn settle(&mut self) {
        let until = self.sent.sent + self.wait;
        let deadline = tokio::time::Instant::from_std(until);
        let mut late = Vec::new();
        for (done, settled) in self.sent.done.iter_mut().zip(&mut self.settled) {
            if settled.is_some() {
                continue;
            }
            *settled = Some(match done {
                None => Settled::Gone,
                Some(rx) => match tokio::time::timeout_at(deadline, rx).await {
                    Ok(Ok(run)) if run.at <= until => Settled::Ran(run),
                    Ok(Ok(_)) => Settled::Unsettled,
                    Err(_) => {
                        if let Some(rx) = done.take() {
                            late.push(rx);
                        }
                        Settled::Unsettled
                    }
                    Ok(Err(_)) => Settled::Gone,
                },
            });
        }
        // The shards that settled run the version now: every listing they made with the one before is in the realm's
        // inbox ahead of this, so the realm's listings (and those reserved) all take the new keys (review R1-10).
        // Any shard that missed the deadline is waited on in the background for one follow-up reindex against the
        // latest committed content, so late listings never keep old search keys.
        if !self.reindexed && crate::realm_host::bazaar_keys_touched(&self.sent.diff) {
            self.reindexed = true;
            self.shared.hub.realm.reindex_bazaar(Arc::clone(&self.sent.content));
            if !late.is_empty() {
                let shared = Arc::clone(&self.shared);
                tokio::spawn(async move {
                    for rx in late {
                        let _ = rx.await;
                    }
                    shared.hub.realm.reindex_bazaar(shared.content.current());
                });
            }
        }
    }

    /// The report, and the change log's line; lets the service's lock go.
    fn report(&mut self) -> (Ended, Value) {
        let wait = self.wait;
        let settled: Vec<Settled> = self
            .settled
            .iter_mut()
            .map(|settled| settled.take().unwrap_or(Settled::Gone))
            .collect();
        let sent = &self.sent;
        let (mut answer, mut warnings) = (std::mem::take(&mut self.answer), std::mem::take(&mut self.warnings));
        self.stages.commit = Some(sent.sent.elapsed());
        answer.insert("result".into(), json!("applied"));
        answer.insert("version".into(), json!(sent.content.version().get()));
        answer.insert("digest".into(), json!(hex(sent.content.digest())));
        answer.insert("shards".into(), settled_json(&settled, sent.content.version()));
        for (shard, settled) in settled.iter().enumerate() {
            match settled {
                Settled::Gone => warnings.push(format!("shard {shard} is gone: it did not take the commit")),
                Settled::Unsettled => warnings.push(format!(
                    "shard {shard} did not settle within {} ms: its reconcile goes on",
                    wait.as_millis()
                )),
                Settled::Ran(_) => {}
            }
        }
        answer.insert("warnings".into(), json!(warnings));
        let steps: Vec<Option<Duration>> = settled
            .iter()
            .map(|settled| match settled {
                Settled::Ran(run) => Some(run.step),
                Settled::Gone | Settled::Unsettled => None,
            })
            .collect();
        answer.insert("timings_us".into(), timings_json(&self.stages, &steps));
        let record = ChangeRecord {
            at_ms: unix_ms(),
            origin: self.asker.origin,
            caller: &self.asker.caller,
            previous: self.previous,
            outcome: Outcome::Applied {
                version: sent.content.version(),
                digest: sent.content.digest(),
            },
            changes: &sent.changes,
            commit: self.commit.as_ref(),
            diff: Some(&sent.diff),
            stages: self.stages,
        };
        self.shared.content.log.append(record.line());
        self.service = None;
        (Ended::Applied, Value::Object(answer))
    }
}

/// What every answer and line of one reload shares.
struct Run<'a> {
    shared: &'a Arc<Shared>,
    asker: &'a Asker,
    previous: ContentVersion,
    commit: Option<&'a GitCommit>,
    dry_run: bool,
}

impl Run<'_> {
    /// No file to change: nothing happened, and nothing is logged. An apply (not a dry run, not the watcher's) made
    /// with `overlay` records it as the current version's overlay: the files are the same, the overlay they come from
    /// is the one asked for (a cleared overlay no longer masks the folder for the watcher).
    fn unchanged(&self, overlay: Option<ChangeSet>) -> (Ended, Value) {
        if let Some(overlay) = overlay
            && !self.dry_run
            && self.asker.origin != Origin::Watch
        {
            self.shared.content.versions().applied_unchanged(overlay);
        }
        let answer = json!({ "result": "unchanged", "version": self.previous.get() });
        (Ended::Unchanged, answer)
    }

    /// The folder moved under the watcher: nothing happened, and nothing is logged.
    fn moved(&self) -> (Ended, Value) {
        let answer = json!({ "result": "moved", "version": self.previous.get() });
        (Ended::Moved, answer)
    }

    /// A refusal: nothing changed. Logged with what was computed (the files, the diff), unless it was a dry run (not
    /// a change).
    fn refused(&self, refusal: Refusal, changes: &ChangeSet, diff: Option<&Diff>, stages: Stages) -> (Ended, Value) {
        if !self.dry_run {
            let record = ChangeRecord {
                at_ms: unix_ms(),
                origin: self.asker.origin,
                caller: &self.asker.caller,
                previous: self.previous,
                outcome: Outcome::Refused {
                    reason: &refusal.reason,
                    problems: &refusal.problems,
                },
                changes,
                commit: self.commit,
                diff,
                stages,
            };
            self.shared.content.log.append(record.line());
        }
        let mut answer = Map::new();
        answer.insert("result".into(), json!("refused"));
        answer.insert("version".into(), json!(self.previous.get()));
        insert_origin(&mut answer, self.asker);
        answer.insert("reason".into(), json!(refusal.reason));
        answer.insert("problems".into(), problems_json(&refusal.problems));
        (
            Ended::Refused {
                content: refusal.content,
            },
            Value::Object(answer),
        )
    }
}

/// The folder's git commit, read off the network runtime's workers; none without a folder.
pub(crate) async fn folder_commit(shared: &Arc<Shared>) -> Option<GitCommit> {
    let folder = shared.content.config.folder.clone()?;
    tokio::task::spawn_blocking(move || git_commit(&folder))
        .await
        .ok()
        .flatten()
}

/// Every file of the folder with `overlay` on top (the grids its maps draw on read too), rescanned on a blocking
/// thread (the start's files when the server has no folder). With the watcher's `quiet` look, the folder is looked at
/// again before and after the rescan: `None` when it no longer looks so (it changed since, or during the rescan).
async fn read_folder(
    shared: &Arc<Shared>,
    reloading: &mut Reloading,
    full: bool,
    overlay: &ChangeSet,
    quiet: Option<Look>,
) -> Result<Option<ChangeSet>, Refusal> {
    let Some(folder) = shared.content.config.folder.clone() else {
        return Ok(Some(shared.content.start_files().cloned().unwrap_or_default()));
    };
    let mut scan = reloading.scan.take().unwrap_or_else(|| FolderScan::new(folder.clone()));
    let current = shared.content.current();
    let over = overlay.clone();
    let looks = Arc::clone(&shared.content.looks);
    let scanned = tokio::task::spawn_blocking(move || {
        if quiet.is_some_and(|quiet| looks.look(&folder) != quiet) {
            return (scan, None);
        }
        let scanned = scan.scan(full, &over, Some(current.source()));
        // What did not change is the current version's allocation from now on.
        scan.share(current.source());
        // The rescan read the folder the quiet look saw only if it still looks so: a checkout that started meanwhile
        // is not committed half-way.
        if quiet.is_some_and(|quiet| looks.look(&folder) != quiet) {
            return (scan, None);
        }
        (scan, Some(scanned))
    })
    .await;
    let Ok((scan, scanned)) = scanned else {
        return Err(Refusal::because(
            "reading the content folder failed (a bug: see the log)",
        ));
    };
    reloading.scan = Some(scan);
    let Some(scanned) = scanned else {
        return Ok(None);
    };
    scanned
        .map(|scan| {
            tracing::debug!(
                files = scan.files.len(),
                read = scan.read,
                read_bytes = scan.read_bytes,
                "the content folder was rescanned"
            );
            Some(scan.files)
        })
        .map_err(|refused| Refusal::content("the content folder is refused", refused.problems()))
}

/// What a question came to by its deadline.
#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Gathered<T> {
    Answered(T),
    /// Answered after the deadline, or not by then.
    Late,
    /// Its task panicked.
    Failed,
}

/// Asks every question at once (each in a task of its own), awaiting them until `deadline`. Each answer carries the
/// instant it was made (a shard's task notes it as it answers): one made after the deadline is [`Gathered::Late`]
/// however soon it is read, whichever order the answers are looked at in (a ready answer is not taken for an early
/// one because its turn came late). An error (busy, gone) is given as it came.
pub(crate) async fn gather<T, F>(asks: Vec<F>, deadline: tokio::time::Instant) -> Vec<Gathered<Result<T, RuntimeError>>>
where
    T: Send + 'static,
    F: Future<Output = Result<(T, Instant), RuntimeError>> + Send + 'static,
{
    let tasks: Vec<_> = asks.into_iter().map(tokio::spawn).collect();
    let until = deadline.into_std();
    let mut gathered = Vec::with_capacity(tasks.len());
    for task in tasks {
        gathered.push(match tokio::time::timeout_at(deadline, task).await {
            Ok(Ok(Ok((answer, at)))) if at <= until => Gathered::Answered(Ok(answer)),
            Ok(Ok(Ok(_))) | Err(_) => Gathered::Late,
            Ok(Ok(Err(error))) => Gathered::Answered(Err(error)),
            Ok(Err(_)) => Gathered::Failed,
        });
    }
    gathered
}

/// Asks every shard what the candidate would touch there (`Shard::impact`), all at once, waiting at most `wait`.
async fn impacts(shared: &Arc<Shared>, prepared: &Arc<Prepared>, wait: Duration) -> Vec<ShardImpact> {
    let asks: Vec<_> = (0..shared.hub.shards.len())
        .map(|shard| {
            let host = Arc::clone(shared);
            let prepared = Arc::clone(prepared);
            async move {
                host.hub
                    .ask(shard, move |host| {
                        (host.shard.impact(prepared.content(), prepared.diff()), Instant::now())
                    })
                    .await
            }
        })
        .collect();
    gather(asks, tokio::time::Instant::now() + wait)
        .await
        .into_iter()
        .map(|gathered| match gathered {
            Gathered::Answered(Ok(impact)) => ShardImpact::Answered(impact),
            Gathered::Answered(Err(RuntimeError::Busy)) => ShardImpact::Busy,
            Gathered::Answered(Err(_)) | Gathered::Failed => ShardImpact::Gone,
            Gathered::Late => ShardImpact::Unanswered,
        })
        .collect()
}

/// The characters saved on the maps the candidate removes (`CharacterRepository::count_on_maps`), or why they could
/// not be read: at most `wait`, so a database that does not answer (a lock on the characters) does not hold the
/// reload, and every later one behind its lock.
async fn saved_references(shared: &Shared, diff: &Diff, wait: Duration) -> Result<Vec<(MapId, u64)>, String> {
    let removed = diff.map_grid().removed();
    if removed.is_empty() {
        return Ok(Vec::new());
    }
    match tokio::time::timeout(wait, shared.characters.0.count_on_maps(removed)).await {
        Ok(counted) => counted.map_err(|error| error.to_string()),
        Err(_) => Err(format!("the database did not answer within {} ms", wait.as_millis())),
    }
}

/// The saved instances of the item definitions the candidate removes (`ItemRepository::count_by_vnum`), or why they
/// could not be counted, waiting at most `wait` (as [`saved_references`]).
async fn saved_items(shared: &Shared, removed: &[ItemVnum], wait: Duration) -> Result<Vec<(ItemVnum, u64)>, String> {
    if removed.is_empty() {
        return Ok(Vec::new());
    }
    match tokio::time::timeout(wait, shared.items.0.count_by_vnum(removed)).await {
        Ok(counted) => counted.map_err(|error| error.to_string()),
        Err(_) => Err(format!("the database did not answer within {} ms", wait.as_millis())),
    }
}

/// The live instances of `removed` the shards hold, from their dry-run answers; `None` when a shard that runs did not
/// answer (busy, or not in time): what it holds is not known. A shard whose thread ended holds no player.
fn live_items_of(impacts: &[ShardImpact], removed: &[ItemVnum]) -> Option<Vec<(ItemVnum, u64)>> {
    if removed.is_empty() {
        return Some(Vec::new());
    }
    let mut live = Vec::new();
    for impact in impacts {
        match impact {
            ShardImpact::Answered(impact) => live.extend_from_slice(&impact.removed_items),
            ShardImpact::Gone => {}
            ShardImpact::Busy | ShardImpact::Unanswered => return None,
        }
    }
    Some(live)
}

/// A shard's count of the live instances of the removed items, made with its block, and when it was made.
type Counted = (Vec<(ItemVnum, u64)>, Instant);

/// The block of the items a production commit removes, set in every shard and on the lobby's character creations
/// (PR #12 P3): none of them is made from the count on. The commit lifts it in each shard as it switches, and on the
/// creations once the host switched ([`ItemBlock::committed`]); dropped before that (the commit refused, the reload
/// abandoned), it lifts both: the shards with [`Inbound::ItemLift`] to each, which the inbox always takes.
///
/// Every shard's block is queued in [`ItemBlock::set`] itself, while the reload holds the service's lock and before it
/// awaits anything, so each is in its inbox before the lift or the commit that ends it (PR #12 Q1: a block queued
/// later by a task of its own came after the lift of a reload refused or dropped meanwhile, and stayed). Each block
/// carries the reload's generation, and a shard ignores a block or lift older than the latest it saw.
struct ItemBlock {
    shared: Arc<Shared>,
    /// The reload's generation ([`super::starts::StartBlock::block`]).
    generation: u64,
    committed: bool,
}

impl ItemBlock {
    /// Blocks `removed` on the creations and, now, in every shard, with each shard's count of their live instances
    /// in the same step: the block, and per shard the receiver of its count (or why it was not queued) and the
    /// deadline for the counts.
    fn set(shared: &Arc<Shared>, removed: &[ItemVnum], waits: ContentWaits) -> (Self, ShardCounts) {
        let generation = shared.content.starts.block(removed);
        let block = Self {
            shared: Arc::clone(shared),
            generation,
            committed: false,
        };
        let deadline = tokio::time::Instant::now() + waits.impact;
        let counts = (0..shared.hub.shards.len())
            .map(|shard| {
                before_block(shared, shard);
                let vnums: Box<[ItemVnum]> = removed.into();
                shared.hub.enqueue(shard, Answer::AtOnce, move |host| {
                    let counted = host.shard.live_items(&vnums);
                    host.handle(Inbound::ItemBlock { generation, vnums }, host.task_time());
                    (counted, Instant::now())
                })
            })
            .collect();
        (block, ShardCounts { counts, deadline })
    }

    /// The commit was sent: each shard lifts the block as it takes it; the host runs the new version, whose starting
    /// items name no removed item (the validation refuses one that does).
    fn committed(mut self) {
        self.committed = true;
        self.shared.content.starts.lift(self.generation);
    }
}

impl Drop for ItemBlock {
    fn drop(&mut self) {
        if self.committed {
            return;
        }
        self.shared.content.starts.lift(self.generation);
        for shard in 0..self.shared.hub.shards.len() {
            // A shard whose thread ended makes nothing more.
            let lift = Inbound::ItemLift {
                generation: self.generation,
            };
            let _ = self.shared.hub.send(shard, Envelope::Message(lift));
        }
    }
}

/// The shards' counts [`ItemBlock::set`] queued, and their deadline.
struct ShardCounts {
    counts: Vec<Result<tokio::sync::oneshot::Receiver<Counted>, RuntimeError>>,
    deadline: tokio::time::Instant,
}

/// A test's look at each shard's block just before it is queued (`service_tests`, PR #12 Q1).
#[cfg(test)]
fn before_block(shared: &Shared, shard: usize) {
    let hook = shared
        .content
        .before_block
        .0
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .clone();
    if let Some(hook) = hook {
        hook(shard);
    }
}

#[cfg(not(test))]
const fn before_block(_: &Shared, _: usize) {}

/// Production's removal check of item definitions again at the commit boundary, under the service's lock (D67,
/// council P4B Y2): the instances live in every shard (asked again now), then those in the saves the worker has not
/// written yet, then the saved ones. An instance only moves forward along that path (a shard's player, its save in
/// the worker, the store), so looked at in that order none is missed between two looks. Nothing makes one after its
/// look either (PR #12 P3): each shard stops making the removed items in the same step as it counts
/// ([`ItemBlock::set`] queued both), and the lobby's character creations are blocked and the ones that read their
/// starting items before are waited for (they are stored before the store is counted). The caller holds the
/// [`ItemBlock`] that lifts the block. Why the commit is refused, or `None`.
async fn removal_at_commit(
    shared: &Arc<Shared>,
    block: &ItemBlock,
    counts: ShardCounts,
    removed: &[ItemVnum],
    waits: ContentWaits,
) -> Option<String> {
    let creations = tokio::time::Instant::now() + waits.saved;
    if !shared.content.starts.creations_ended(block.generation, creations).await {
        return Some(format!(
            "a character creation did not end within {} ms of the commit's count: nothing changed; try again",
            waits.saved.as_millis()
        ));
    }
    let asks: Vec<_> = counts
        .counts
        .into_iter()
        .map(|queued| async move { queued?.await.map_err(|_| RuntimeError::ShardGone) })
        .collect();
    let mut live = 0u64;
    for gathered in gather(asks, counts.deadline).await {
        match gathered {
            Gathered::Answered(Ok(counts)) => live += counts.iter().map(|&(_, count)| count).sum::<u64>(),
            Gathered::Answered(Err(RuntimeError::ShardGone)) | Gathered::Failed => {}
            Gathered::Answered(Err(_)) | Gathered::Late => {
                return Some(
                    "a shard did not count its instances of the removed items at the commit: nothing changed; try again"
                        .to_owned(),
                );
            }
        }
    }
    let pending = shared.hub.saves.items_pending(removed);
    let saved = match saved_items(shared, removed, waits.saved).await {
        Ok(saved) => saved.iter().map(|&(_, count)| count).sum::<u64>(),
        Err(error) => {
            return Some(format!(
                "production refuses removing item definitions whose instances cannot be counted: {error}"
            ));
        }
    };
    let total = live.saturating_add(pending).saturating_add(saved);
    (total > 0).then(|| {
        format!(
            "production refuses removing item definitions with instances: {total} found at the commit ({live} live, \
             {pending} in saves being written, {saved} saved), made since the dry run"
        )
    })
}

/// A digest as 16 hex digits.
pub fn hex(digest: u64) -> String {
    format!("{digest:016x}")
}

fn insert_origin(answer: &mut Map<String, Value>, asker: &Asker) {
    let (origin, to) = origin_name(asker.origin);
    answer.insert("origin".into(), json!(origin));
    if let Some(to) = to {
        answer.insert("rollback_to".into(), json!(to));
    }
    answer.insert("caller".into(), json!(asker.caller));
}

fn impacts_json(impacts: &[ShardImpact]) -> Value {
    impacts
        .iter()
        .enumerate()
        .map(|(shard, impact)| {
            let (state, detail) = match impact {
                ShardImpact::Answered(impact) => ("answered", Some(report::impact(impact))),
                ShardImpact::Busy => ("busy", None),
                ShardImpact::Gone => ("gone", None),
                ShardImpact::Unanswered => ("unanswered", None),
            };
            let mut value = json!({ "shard": shard, "state": state });
            if let (Some(Value::Object(detail)), Value::Object(value)) = (detail, &mut value) {
                value.extend(detail);
            }
            value
        })
        .collect()
}

/// The saved references, with a warning per map (the owner's answer: a release may remove a map characters are saved
/// on; they enter at the safe place at their next login).
fn saved_json(saved: &Result<Vec<(MapId, u64)>, String>, warnings: &mut Vec<String>) -> Value {
    match saved {
        Ok(saved) => saved
            .iter()
            .map(|&(map, characters)| {
                warnings.push(format!(
                    "{characters} character(s) are saved on map {map}, which this version removes: they enter at the \
                     safe place at their next login"
                ));
                json!({ "map": map.get(), "characters": characters })
            })
            .collect(),
        Err(error) => {
            warnings.push(format!(
                "the characters saved on the removed maps could not be counted: {error}"
            ));
            Value::Null
        }
    }
}

fn settled_json(settled: &[Settled], version: ContentVersion) -> Value {
    settled
        .iter()
        .enumerate()
        .map(|(shard, settled)| match settled {
            Settled::Ran(run) => match &run.report {
                Some(report) if report.version == version => {
                    let mut value = json!({ "shard": shard, "state": "settled" });
                    if let (Value::Object(detail), Value::Object(value)) =
                        (report::reconciled(report, &run.places), &mut value)
                    {
                        value.extend(detail);
                    }
                    value
                }
                // A stopped shard ignores a commit (it lets every player go): nothing to reconcile there.
                _ => json!({ "shard": shard, "state": "stopped" }),
            },
            Settled::Gone => json!({ "shard": shard, "state": "gone" }),
            Settled::Unsettled => json!({ "shard": shard, "state": "unsettled" }),
        })
        .collect()
}

fn timings_json(stages: &Stages, steps: &[Option<Duration>]) -> Value {
    let us = |stage: Option<Duration>| stage.map(report::micros);
    json!({
        "read": us(stages.read),
        "parse": us(stages.parse),
        "validate": us(stages.validate),
        "diff": us(stages.diff),
        "plan": us(stages.plan),
        "commit": us(stages.commit),
        "shard_steps": steps.iter().map(|&step| us(step)).collect::<Vec<_>>(),
    })
}
