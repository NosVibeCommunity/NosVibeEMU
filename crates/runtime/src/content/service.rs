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
//! The service's lock ([`super::ContentHost::reloading`]) is held from the change set to the report: a command that
//! finds it taken is refused as busy; the watcher waits for it. A refused reload or a dry run changes nothing: not
//! the host's version, not a shard, not the overlay.

use super::log::{ChangeRecord, Outcome, Stages, origin_name, problems_json};
use super::report;
use super::source::{FolderScan, GitCommit, git_commit};
use super::unix_ms;
use crate::host::{CommitRun, Envelope};
use crate::runtime::{RuntimeError, Shared};
use content::{ChangeSet, Content, ContentVersion, Diff, Origin, PlanId, Prepared, Problem, RollbackError, StageError};
use ids::MapId;
use serde_json::{Map, Value, json};
use shard::{Commit, Impact};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tokio::sync::oneshot;

/// How long the service waits for every shard to settle a commit (its reconcile work run and flushed) before it
/// reports the shards that did not as `unsettled`: the commit stays, their work goes on.
pub(crate) const SETTLE_WAIT: Duration = Duration::from_secs(10);

/// How long the dry run waits for the shards' impacts before it reports those that did not answer.
pub(crate) const IMPACT_WAIT: Duration = Duration::from_secs(10);

/// What the service keeps between reloads, behind its lock.
#[derive(Debug, Default)]
pub(crate) struct Reloading {
    /// The folder rescan, with the bytes it read (none before the first rescan, or after one that panicked).
    scan: Option<FolderScan>,
}

/// What a reload works from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Wanted {
    /// The folder rescanned (every file read when `full`), with the overlay on top.
    Folder { full: bool },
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
    /// Refused: nothing changed.
    Refused,
}

/// A refusal before anything changed: why, and the content's problems when it was the content.
#[derive(Debug)]
struct Refusal {
    reason: String,
    problems: Vec<Problem>,
}

impl Refusal {
    fn because(reason: impl Into<String>) -> Self {
        Self {
            reason: reason.into(),
            problems: Vec::new(),
        }
    }
}

/// A shard's answer to the dry run.
#[derive(Debug)]
enum ShardImpact {
    Answered(Impact),
    Busy,
    Gone,
    /// Not within [`IMPACT_WAIT`].
    Unanswered,
}

/// How a shard took a commit.
#[derive(Debug)]
enum Settled {
    /// It ran the commit's reconcile work and flushed (or, stopped, ignored the commit: its report is not this one's).
    Ran(CommitRun),
    /// It ended or was poisoned first, or its thread had ended when the commit was sent.
    Gone,
    /// Not within [`SETTLE_WAIT`]: its work goes on.
    Unsettled,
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
    /// The version was prepared against another than the current one.
    Stale(StageError),
}

impl Shared {
    /// Commits a prepared version to the world (D39): under the lock clock changes take, a place in every running
    /// shard's inbox (all or none), the host's version switched, then every shard sent the commit, so commits and
    /// clock changes reach every shard in one order. Once sent it cannot fail: a shard that ended or is poisoned is
    /// reported `gone`.
    ///
    /// # Errors
    /// [`CommitRefused`]: nothing changed, neither the host's version nor a shard.
    pub(crate) fn commit_content(
        &self,
        prepared: Prepared,
        origin: Origin,
        at_ms: u64,
    ) -> Result<CommitSent, CommitRefused> {
        let _changing = self.global_change();
        if self.hub.stopping() {
            return Err(CommitRefused::Stopping);
        }
        self.admit_changes().map_err(|_| CommitRefused::Busy)?;
        let committed = match self.content.versions().commit(prepared, origin, at_ms) {
            Ok(committed) => committed,
            Err(stale) => {
                self.release_changes(self.hub.shards.len());
                return Err(CommitRefused::Stale(stale));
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

/// Runs one reload: the change set `wanted` names, prepared against the current version, the dry run, and unless
/// `dry_run` the commit, its settling, the report and the change log's line. The caller holds the service's lock.
pub(crate) async fn reload(
    shared: &Arc<Shared>,
    reloading: &mut Reloading,
    wanted: Wanted,
    asker: &Asker,
    dry_run: bool,
) -> (Ended, Value) {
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
    // 1. The candidate.
    let prepared = match wanted {
        Wanted::Folder { full } => {
            let started = Instant::now();
            let files = match read_folder(shared, reloading, full).await {
                Ok(files) => files,
                Err(refusal) => return run.refused(refusal, &ChangeSet::new(), None, stages).await,
            };
            if shared.content.config.folder.is_some() {
                stages.read = Some(started.elapsed());
            }
            let changes = shared.content.versions().changes_from(&files);
            if changes.is_empty() {
                return run.unchanged();
            }
            let current = shared.content.current();
            let logged = changes.clone();
            match tokio::task::spawn_blocking(move || content::prepare(&current, changes)).await {
                Ok(Ok(prepared)) => prepared,
                Ok(Err(refused)) => {
                    let refusal = Refusal {
                        reason: "the content is refused".into(),
                        problems: refused.problems().to_vec(),
                    };
                    return run.refused(refusal, &logged, None, stages).await;
                }
                Err(_) => {
                    let refusal = Refusal::because("preparing the content failed (a bug: see the log)");
                    return run.refused(refusal, &logged, None, stages).await;
                }
            }
        }
        Wanted::Staged(plan) => {
            let taken = shared.content.versions().take_staged(plan);
            match taken {
                Ok(prepared) => prepared,
                Err(error) => {
                    return run
                        .refused(Refusal::because(error.to_string()), &ChangeSet::new(), None, stages)
                        .await;
                }
            }
        }
        Wanted::Rollback(to) => {
            // The versions' lock is held while the rollback is prepared (on a blocking thread): `Versions` makes it
            // from the target's own tables, which it shares.
            let host = Arc::clone(shared);
            match tokio::task::spawn_blocking(move || host.content.versions().prepare_rollback(to)).await {
                Ok(Ok(prepared)) => prepared,
                Ok(Err(RollbackError::NotRetained(version))) => {
                    let refusal = Refusal::because(format!(
                        "version {version} is not retained: content.status lists those that are"
                    ));
                    return run.refused(refusal, &ChangeSet::new(), None, stages).await;
                }
                Ok(Err(RollbackError::Refused(refused))) => {
                    let refusal = Refusal {
                        reason: "the version's files are refused".into(),
                        problems: refused.problems().to_vec(),
                    };
                    return run.refused(refusal, &ChangeSet::new(), None, stages).await;
                }
                Err(_) => {
                    let refusal = Refusal::because("preparing the rollback failed (a bug: see the log)");
                    return run.refused(refusal, &ChangeSet::new(), None, stages).await;
                }
            }
        }
    };
    if prepared.changes().is_empty() {
        return run.unchanged();
    }
    let timings = prepared.timings();
    stages.parse = Some(timings.parse);
    stages.validate = Some(timings.validate);
    stages.diff = Some(timings.diff);

    // 2. The dry run.
    let started = Instant::now();
    let prepared = Arc::new(prepared);
    let impacts = impacts(shared, &prepared).await;
    let saved = saved_references(shared, prepared.diff()).await;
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
    let unanswered = impacts
        .iter()
        .filter(|impact| !matches!(impact, ShardImpact::Answered(_)))
        .count();
    if unanswered > 0 {
        warnings.push(format!(
            "{unanswered} shard(s) did not answer the dry run: what the change touches there is not shown"
        ));
    }

    if dry_run {
        let plan = Arc::into_inner(prepared).map(|prepared| shared.content.versions().stage(prepared));
        if plan.is_none() {
            warnings.push("the plan is not staged: a shard still holds its question; plan again".into());
        }
        answer.insert("result".into(), json!("planned"));
        answer.insert("plan".into(), json!(plan.map(PlanId::get)));
        answer.insert("warnings".into(), json!(warnings));
        answer.insert("timings_us".into(), timings_json(&stages, &[]));
        return (Ended::Planned, Value::Object(answer));
    }

    // 3. The commit.
    let Some(prepared) = Arc::into_inner(prepared) else {
        // A shard that did not answer still holds the candidate in its inbox.
        let refusal = Refusal::because("a shard did not answer the dry run in time: nothing changed; try again");
        return run.refused(refusal, &ChangeSet::new(), None, stages).await;
    };
    let changes = prepared.changes().clone();
    let sent = match shared.commit_content(prepared, asker.origin, unix_ms()) {
        Ok(sent) => sent,
        Err(refused) => {
            let reason = match refused {
                CommitRefused::Busy => "a shard is busy: nothing changed; try again".to_owned(),
                CommitRefused::Stopping => "the world stops: nothing changed".to_owned(),
                CommitRefused::Stale(error) => error.to_string(),
            };
            return run.refused(Refusal::because(reason), &changes, None, stages).await;
        }
    };
    if let Some(scan) = &mut reloading.scan {
        // The next rescan compares the folder with the new version's bytes by pointer.
        scan.share(sent.content.source());
    }
    tracing::info!(version = %sent.content.version(), %previous, origin = %asker.origin, caller = %asker.caller,
        diff = %sent.diff, "content committed");

    // 4. Settling.
    let settled = settle(sent.done, sent.sent).await;
    stages.commit = Some(sent.sent.elapsed());
    answer.insert("result".into(), json!("applied"));
    answer.insert("version".into(), json!(sent.content.version().get()));
    answer.insert("digest".into(), json!(hex(sent.content.digest())));
    answer.insert("shards".into(), settled_json(&settled, sent.content.version()));
    for (shard, settled) in settled.iter().enumerate() {
        match settled {
            Settled::Gone => warnings.push(format!("shard {shard} is gone: it did not take the commit")),
            Settled::Unsettled => warnings.push(format!(
                "shard {shard} did not settle within {} s: its reconcile goes on",
                SETTLE_WAIT.as_secs()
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
    answer.insert("timings_us".into(), timings_json(&stages, &steps));
    let record = ChangeRecord {
        at_ms: unix_ms(),
        origin: asker.origin,
        caller: &asker.caller,
        previous,
        outcome: Outcome::Applied {
            version: sent.content.version(),
            digest: sent.content.digest(),
        },
        changes: &sent.changes,
        commit: folder_commit.as_ref(),
        diff: Some(&sent.diff),
        stages,
    };
    log(shared, record.line()).await;
    (Ended::Applied, Value::Object(answer))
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
    /// No file to change: nothing happened, and nothing is logged.
    fn unchanged(&self) -> (Ended, Value) {
        let answer = json!({ "result": "unchanged", "version": self.previous.get() });
        (Ended::Unchanged, answer)
    }

    /// A refusal: nothing changed. Logged, unless it was a dry run (not a change).
    async fn refused(
        &self,
        refusal: Refusal,
        changes: &ChangeSet,
        diff: Option<&Diff>,
        stages: Stages,
    ) -> (Ended, Value) {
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
            log(self.shared, record.line()).await;
        }
        let mut answer = Map::new();
        answer.insert("result".into(), json!("refused"));
        answer.insert("version".into(), json!(self.previous.get()));
        insert_origin(&mut answer, self.asker);
        answer.insert("reason".into(), json!(refusal.reason));
        answer.insert("problems".into(), problems_json(&refusal.problems));
        (Ended::Refused, Value::Object(answer))
    }
}

/// Appends a line to the change log, off the network runtime's workers. A line that cannot be written is logged and
/// kept in memory (`log.rs`): the reload goes on.
async fn log(shared: &Arc<Shared>, line: Value) {
    let host = Arc::clone(shared);
    let _ = tokio::task::spawn_blocking(move || host.content.log.append(line)).await;
}

/// The folder's git commit, read off the network runtime's workers; none without a folder.
pub(crate) async fn folder_commit(shared: &Arc<Shared>) -> Option<GitCommit> {
    let folder = shared.content.config.folder.clone()?;
    tokio::task::spawn_blocking(move || git_commit(&folder))
        .await
        .ok()
        .flatten()
}

/// Every file of the folder, rescanned on a blocking thread (the start's files when the server has no folder).
async fn read_folder(shared: &Arc<Shared>, reloading: &mut Reloading, full: bool) -> Result<ChangeSet, Refusal> {
    let Some(folder) = shared.content.config.folder.clone() else {
        return Ok(shared.content.start_files().clone());
    };
    let mut scan = reloading.scan.take().unwrap_or_else(|| FolderScan::new(folder));
    let current = shared.content.current();
    // The grids the overlay's maps draw on are read too.
    let over = shared.content.versions().overlay().clone();
    let scanned = tokio::task::spawn_blocking(move || {
        let scanned = scan.scan(full, &over);
        // What did not change is the current version's allocation from now on.
        scan.share(current.source());
        (scan, scanned)
    })
    .await;
    let Ok((scan, scanned)) = scanned else {
        return Err(Refusal::because(
            "reading the content folder failed (a bug: see the log)",
        ));
    };
    reloading.scan = Some(scan);
    scanned
        .map(|scan| {
            tracing::debug!(
                files = scan.files.len(),
                read = scan.read,
                read_bytes = scan.read_bytes,
                "the content folder was rescanned"
            );
            scan.files
        })
        .map_err(|refused| Refusal {
            reason: "the content folder is refused".into(),
            problems: refused.problems().to_vec(),
        })
}

/// Asks every shard what the candidate would touch there (`Shard::impact`), all at once, waiting at most
/// [`IMPACT_WAIT`].
async fn impacts(shared: &Arc<Shared>, prepared: &Arc<Prepared>) -> Vec<ShardImpact> {
    let asks: Vec<_> = (0..shared.hub.shards.len())
        .map(|shard| {
            let host = Arc::clone(shared);
            let prepared = Arc::clone(prepared);
            tokio::spawn(async move {
                host.hub
                    .ask(shard, move |host| {
                        host.shard.impact(prepared.content(), prepared.diff())
                    })
                    .await
            })
        })
        .collect();
    let deadline = tokio::time::Instant::now() + IMPACT_WAIT;
    let mut impacts = Vec::with_capacity(asks.len());
    for ask in asks {
        impacts.push(match tokio::time::timeout_at(deadline, ask).await {
            Ok(Ok(Ok(impact))) => ShardImpact::Answered(impact),
            Ok(Ok(Err(RuntimeError::Busy))) => ShardImpact::Busy,
            Ok(_) => ShardImpact::Gone,
            Err(_) => ShardImpact::Unanswered,
        });
    }
    impacts
}

/// The characters saved on the maps the candidate removes (`CharacterRepository::count_on_maps`), or why they could
/// not be read.
async fn saved_references(shared: &Shared, diff: &Diff) -> Result<Vec<(MapId, u64)>, String> {
    let removed = diff.map_grid().removed();
    if removed.is_empty() {
        return Ok(Vec::new());
    }
    shared
        .characters
        .0
        .count_on_maps(removed)
        .await
        .map_err(|error| error.to_string())
}

/// Waits for every shard's completion of a commit, at most until [`SETTLE_WAIT`] after it was sent.
async fn settle(done: Vec<Option<oneshot::Receiver<CommitRun>>>, sent: Instant) -> Vec<Settled> {
    let deadline = tokio::time::Instant::from_std(sent + SETTLE_WAIT);
    let mut settled = Vec::with_capacity(done.len());
    for done in done {
        settled.push(match done {
            None => Settled::Gone,
            Some(done) => match tokio::time::timeout_at(deadline, done).await {
                Ok(Ok(run)) => Settled::Ran(run),
                Ok(Err(_)) => Settled::Gone,
                Err(_) => Settled::Unsettled,
            },
        });
    }
    settled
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
                    if let (Value::Object(detail), Value::Object(value)) = (report::reconciled(report), &mut value) {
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
