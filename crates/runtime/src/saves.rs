//! The save worker: write-behind saves of characters, on the network runtime (`docs/spec/world/saves.md`).
//!
//! The shards emit snapshots (`shard::Outbound::Save`); the worker writes them with
//! `CharacterRepository::save_character` and answers each one ([`SaveAnswer`]), so the shard can clear or set its dirty
//! flag and the host can complete a session's exit once its final save is durable (D22).
//!
//! - **One save in flight per character.** A snapshot that arrives while another is being written waits; a newer one
//!   replaces it (the older is answered [`SaveOutcome::Superseded`]): only the newest state matters.
//! - **Retries.** A failure of the database is retried with a doubling backoff ([`SavePolicy`]); a value that does not
//!   fit its column, or a corrupt row, fails at once (the same snapshot would fail again). A newer
//!   snapshot that arrives during the wait replaces the one being retried. After the last attempt the save is
//!   answered [`SaveOutcome::Failed`].
//! - **Claims** (sessions open question 7). A character is *claimed* by each session that takes it in the world
//!   ([`SaveWorker::claim`]); the worker keeps the **latest claim** on the character after its session lets go
//!   ([`SaveWorker::release`]), so "is this snapshot still the newest state?" never depends on whether a session holds
//!   the character right now. The rule (`docs/spec/world/saves.md` §4): a snapshot of a session that is not the latest
//!   claim is never written ([`SaveOutcome::TakenOver`]); one with a newer snapshot of its session waiting is replaced
//!   ([`SaveOutcome::Superseded`]); any other is the newest state there is, and is written: when the store refuses it
//!   as stale, above the stored version. The claim returns the highest version the worker took for the character,
//!   so the new session's versions start above every version an older one wrote, and the last state written when it
//!   is newer than the row the session entered with (a write that landed after the row was read).
//! - **Memory.** A character whose last session let go and whose saves are answered is remembered for
//!   [`SavePolicy::remember`], then forgotten: the memory is bounded by the characters online and those that left
//!   within that time.

use crate::config::SavePolicy;
use ids::{AccountId, CharacterId, CharacterSlot, ItemVnum};
use persistence::{CharacterRepository, CharacterSnapshot, RepoError, SaveCharacterError};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Instant;
use tokio::sync::Notify;
use world::SessionId;

/// A snapshot to write.
#[derive(Clone, Debug, PartialEq)]
pub struct SaveJob {
    /// The shard that emitted it: the answer goes back there.
    pub shard: usize,
    /// The session holding the character when it was taken.
    pub session: SessionId,
    /// The character's account and slot: where the worker reads the stored version again when the store refuses the
    /// owner's snapshot as stale.
    pub account: AccountId,
    /// See `account`.
    pub slot: CharacterSlot,
    /// The version: above every earlier one of the same session.
    pub version: u64,
    /// What to write (its ID is the character's).
    pub snapshot: CharacterSnapshot,
}

impl SaveJob {
    /// The character.
    #[must_use]
    pub const fn character(&self) -> CharacterId {
        self.snapshot.id
    }
}

/// What became of a snapshot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SaveOutcome {
    /// It is stored.
    Durable,
    /// It was not written because a newer snapshot of the same session waits: that one is written instead.
    Superseded,
    /// It was not written because a later session claimed the character (a takeover): the session's state is lost
    /// to the newer session's.
    TakenOver,
    /// The database refused it on every attempt, or the character is gone.
    Failed,
}

/// The worker's answer to a [`SaveJob`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SaveAnswer {
    /// The shard of the job.
    pub shard: usize,
    /// The session of the job.
    pub session: SessionId,
    /// The character.
    pub character: CharacterId,
    /// The version of the job.
    pub version: u64,
    /// The version the state is stored under: `version`, or above it when the worker found an older session's later
    /// save stored and wrote this one over it (a refresh under the claim). The session's next versions must be above.
    pub stored: u64,
    /// What became of it.
    pub outcome: SaveOutcome,
}

/// Where answers go: the host routes them to the shard's inbox (tests collect them).
pub type AnswerSink = Arc<dyn Fn(SaveAnswer) + Send + Sync>;

/// The last state the worker wrote for a character.
#[derive(Clone, Debug, PartialEq)]
pub struct Written {
    /// The version it is stored under.
    pub version: u64,
    /// What was written.
    pub snapshot: CharacterSnapshot,
}

/// What a session's claim on a character returns.
#[derive(Clone, Debug, PartialEq)]
pub struct Claimed {
    /// The highest version the worker took for the character (0 when none): the session's versions start above it.
    /// When `newer` is not stored, the floor is also above the version the session read: the row it read is behind
    /// the state it enters with, so the shard counts the character as unsaved and writes that state itself.
    pub floor: u64,
    /// The newest state the worker wrote or is writing, when it is newer than the row the session read: the session
    /// must enter with it, not with the row it read.
    pub newer: Option<Written>,
    /// Whether `newer` is recorded as stored. When it is still being written (the store may hold it already, or the
    /// write may fail), the session takes its state but keeps the version it read, so it saves that state itself.
    pub newer_stored: bool,
}

/// The worker's state of one character.
#[derive(Debug)]
struct Slot {
    /// The latest session that claimed the character. It stays after that session lets go: a snapshot of any other
    /// session is older than this one's state and is never written.
    claim: SessionId,
    /// Whether `claim` still holds the character in the world (it has not let go).
    holding: bool,
    /// The highest version taken for the character (written, waiting or being written).
    highest: u64,
    /// The last state written.
    written: Option<Written>,
    /// The snapshot a task is writing now. A claim between the store's commit and the record of `written` enters
    /// with it: the store may already hold it, and it is the newest state of the character either way.
    writing: Option<Written>,
    /// The snapshot waiting for the one in flight (always of `claim`).
    waiting: Option<SaveJob>,
    /// Whether a task is writing the character's snapshots.
    in_flight: bool,
    /// When the slot went idle, the time it may be forgotten.
    forget_at: Option<Instant>,
}

impl Slot {
    const fn new(claim: SessionId) -> Self {
        Self {
            claim,
            holding: true,
            highest: 0,
            written: None,
            writing: None,
            waiting: None,
            in_flight: false,
            forget_at: None,
        }
    }

    /// Whether nothing needs the slot any more: its session let go, nothing waits or is being written.
    const fn is_idle(&self) -> bool {
        !self.holding && self.waiting.is_none() && !self.in_flight
    }
}

/// What becomes of a snapshot of `session`, decided from the character's slot (`docs/spec/world/saves.md` §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Verdict {
    /// The newest state there is: write it (above the stored version if the store refuses it as stale).
    Write,
    /// A newer snapshot of the same session waits.
    Superseded,
    /// A later session claimed the character, or the worker no longer knows it.
    TakenOver,
}

impl Verdict {
    fn of(slot: Option<&Slot>, session: SessionId) -> Self {
        match slot {
            Some(slot) if slot.claim != session => Self::TakenOver,
            Some(slot) if slot.waiting.is_some() => Self::Superseded,
            Some(_) => Self::Write,
            // A slot is never forgotten while one of its snapshots is in flight.
            None => Self::TakenOver,
        }
    }
}

#[derive(Debug, Default)]
struct State {
    slots: HashMap<CharacterId, Slot>,
    /// Idle slots to forget, in the order they went idle (each checked against its own `forget_at`).
    idle: VecDeque<(Instant, CharacterId)>,
    /// Tasks writing.
    active: usize,
}

impl State {
    /// Marks `character`'s slot as idle if it is, and forgets the idle slots whose time came.
    fn settle(&mut self, character: CharacterId, remember: std::time::Duration) {
        let now = Instant::now();
        if let Entry::Occupied(mut slot) = self.slots.entry(character)
            && slot.get().is_idle()
        {
            if remember.is_zero() {
                slot.remove();
            } else {
                let at = now + remember;
                slot.get_mut().forget_at = Some(at);
                self.idle.push_back((at, character));
            }
        }
        self.forget(now);
    }

    /// Forgets the idle slots whose time came.
    fn forget(&mut self, now: Instant) {
        while let Some(&(at, character)) = self.idle.front() {
            if at > now {
                break;
            }
            self.idle.pop_front();
            if let Entry::Occupied(slot) = self.slots.entry(character)
                && slot.get().is_idle()
                && slot.get().forget_at.is_some_and(|forget| forget <= now)
            {
                slot.remove();
            }
        }
    }

    fn verdict(&self, job: &SaveJob) -> Verdict {
        Verdict::of(self.slots.get(&job.character()), job.session)
    }
}

struct Shared {
    state: Mutex<State>,
    /// How many of the next saves are answered failed without being written (`saves.fail`, development only).
    failing: AtomicU32,
    idle: Notify,
    repository: Arc<dyn CharacterRepository>,
    policy: SavePolicy,
    answer: AnswerSink,
}

impl fmt::Debug for Shared {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Shared")
            .field("state", &self.state)
            .field("policy", &self.policy)
            .finish_non_exhaustive()
    }
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        // Nothing panics while holding the lock.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn answer(&self, job: &SaveJob, outcome: SaveOutcome) {
        self.answer_stored(job, outcome, job.version);
    }

    fn answer_stored(&self, job: &SaveJob, outcome: SaveOutcome, stored: u64) {
        (self.answer)(SaveAnswer {
            shard: job.shard,
            session: job.session,
            character: job.character(),
            version: job.version,
            stored,
            outcome,
        });
    }

    /// What becomes of `job` now (§4's rule).
    fn verdict(&self, job: &SaveJob) -> Verdict {
        self.state().verdict(job)
    }

    /// Raises the highest version taken for a character (a renumbered write), and records it as the version of the
    /// snapshot being written.
    fn took(&self, character: CharacterId, version: u64) {
        if let Some(slot) = self.state().slots.get_mut(&character) {
            slot.highest = slot.highest.max(version);
            if let Some(writing) = &mut slot.writing {
                writing.version = version;
            }
        }
    }
}

/// The save worker (see the module documentation). Cheap to clone.
#[derive(Clone, Debug)]
pub struct SaveWorker {
    shared: Arc<Shared>,
    runtime: tokio::runtime::Handle,
}

impl SaveWorker {
    /// A worker writing to `repository` on `runtime`, answering through `answer`.
    #[must_use]
    pub fn new(
        repository: Arc<dyn CharacterRepository>,
        policy: SavePolicy,
        runtime: tokio::runtime::Handle,
        answer: AnswerSink,
    ) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State::default()),
                failing: AtomicU32::new(0),
                idle: Notify::new(),
                repository,
                policy,
                answer,
            }),
            runtime,
        }
    }

    /// `session` takes `character` in the world (`stored`: the version of the row it read): from now on it is the
    /// latest claim, and only its snapshots are written. A snapshot of another session still waiting is dropped
    /// ([`SaveOutcome::TakenOver`]); one being written finishes, but is not retried or written over a refusal.
    /// Returns the highest version taken so far, and the newest state the worker knows when it is newer than the row
    /// read: the dropped one (the older session's last state, which the new session then carries and saves itself),
    /// else the one being written, else the last one written if its version is above `stored`.
    ///
    /// The first two are ordered by when they were taken, not by their numbers: a write renumbered above a refusal
    /// carries a version unrelated to the session's own numbering, and either is newer than any row, since every
    /// write of the character goes through this worker and the row holds at most the one being written.
    pub fn claim(&self, character: CharacterId, session: SessionId, stored: u64) -> Claimed {
        let mut state = self.shared.state();
        state.forget(Instant::now());
        let slot = state.slots.entry(character).or_insert_with(|| Slot::new(session));
        slot.claim = session;
        slot.holding = true;
        slot.forget_at = None;
        let dropped = slot.waiting.take_if(|job| job.session != session);
        let unstored = dropped
            .as_ref()
            .map(|job| Written {
                version: job.version,
                snapshot: job.snapshot.clone(),
            })
            .or_else(|| slot.writing.clone());
        let newest = match unstored {
            Some(state) => Some((state, false)),
            None => slot
                .written
                .clone()
                .filter(|state| state.version > stored)
                .map(|state| (state, true)),
        };
        // A state handed over unstored may never be stored (the write in flight can be refused or fail): the floor
        // above the row read keeps the session from counting itself as saved.
        let unstored = newest.as_ref().is_some_and(|(_, stored)| !*stored);
        let claimed = Claimed {
            floor: if unstored {
                slot.highest.max(stored + 1)
            } else {
                slot.highest
            },
            newer_stored: newest.as_ref().is_some_and(|(_, stored)| *stored),
            newer: newest.map(|(state, _)| state),
        };
        drop(state);
        if let Some(job) = dropped {
            tracing::warn!(%character, %session, superseded = %job.session, version = job.version,
                "a newer session took the character: an older session's waiting save was dropped, its state goes \
                 with the new session");
            self.shared.answer(&job, SaveOutcome::TakenOver);
        }
        claimed
    }

    /// `session` let go of `character` (it left the world, or never entered). Its snapshots already taken are still
    /// written while it is the latest claim; the worker forgets the character [`SavePolicy::remember`] after they are.
    pub fn release(&self, character: CharacterId, session: SessionId) {
        let mut state = self.shared.state();
        if let Some(slot) = state.slots.get_mut(&character)
            && slot.claim == session
        {
            slot.holding = false;
        }
        state.settle(character, self.shared.policy.remember);
    }

    /// Takes a snapshot to write. A snapshot of a session that is not the latest claim on the character, or let go
    /// of it, is answered [`SaveOutcome::TakenOver`] at once.
    pub fn submit(&self, job: SaveJob) {
        let character = job.character();
        let mut state = self.shared.state();
        let Some(slot) = state
            .slots
            .get_mut(&character)
            .filter(|slot| slot.claim == job.session && slot.holding)
        else {
            drop(state);
            tracing::warn!(%character, session = %job.session, version = job.version,
                "a save of a session that no longer holds the character was dropped");
            self.shared.answer(&job, SaveOutcome::TakenOver);
            return;
        };
        slot.highest = slot.highest.max(job.version);
        let replaced = slot.waiting.replace(job);
        let start = !slot.in_flight;
        if start {
            slot.in_flight = true;
            state.active += 1;
        }
        drop(state);
        if let Some(older) = replaced {
            self.shared.answer(&older, SaveOutcome::Superseded);
        }
        if start {
            self.runtime.spawn(write(Arc::clone(&self.shared), character));
        }
    }

    /// Answers the next `count` saves failed without writing them (`saves.fail`, development only: the failure path of
    /// a durable answer, D141); 0 stops it.
    pub fn fail_next(&self, count: u32) {
        self.shared.failing.store(count, Ordering::Release);
    }

    /// How many instances of `vnums` the snapshots not written yet hold (waiting, or being written): with the shards'
    /// live ones and the store's, every instance there is (the content service's removal check, D67).
    #[must_use]
    pub fn items_pending(&self, vnums: &[ItemVnum]) -> u64 {
        let count = |snapshot: &CharacterSnapshot| {
            snapshot.items.as_deref().map_or(0, |items| {
                items.iter().filter(|item| vnums.contains(&item.values.vnum)).count() as u64
            })
        };
        let state = self.shared.state();
        state
            .slots
            .values()
            .map(|slot| {
                slot.waiting.as_ref().map_or(0, |job| count(&job.snapshot))
                    + slot.writing.as_ref().map_or(0, |written| count(&written.snapshot))
            })
            .sum()
    }

    /// Whether no save is being written or waiting.
    #[must_use]
    pub fn is_idle(&self) -> bool {
        self.shared.state().active == 0
    }

    /// Waits until no save is being written or waiting, at most until `deadline`; whether it got there.
    pub async fn drained(&self, deadline: tokio::time::Instant) -> bool {
        loop {
            let notified = self.shared.idle.notified();
            let mut notified = std::pin::pin!(notified);
            notified.as_mut().enable();
            if self.is_idle() {
                return true;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return self.is_idle();
            }
        }
    }
}

/// Writes the snapshots of `character` one after the other until none waits.
async fn write(shared: Arc<Shared>, character: CharacterId) {
    loop {
        let job = {
            let mut state = shared.state();
            let job = state.slots.get_mut(&character).and_then(|slot| {
                let job = slot.waiting.take();
                slot.writing = job.as_ref().map(|job| Written {
                    version: job.version,
                    snapshot: job.snapshot.clone(),
                });
                job
            });
            if job.is_none() {
                if let Some(slot) = state.slots.get_mut(&character) {
                    slot.in_flight = false;
                }
                state.settle(character, shared.policy.remember);
                state.active -= 1;
                let idle = state.active == 0;
                drop(state);
                if idle {
                    shared.idle.notify_waiters();
                }
                return;
            }
            job
        };
        let Some(job) = job else { return };
        let (outcome, stored) = write_one(&shared, &job).await;
        let answer = SaveAnswer {
            shard: job.shard,
            session: job.session,
            character,
            version: job.version,
            stored,
            outcome,
        };
        // Recorded before the answer, under the lock a claim takes, in one step with the end of `writing`: a session
        // claiming the character from now on enters with this state if it read an older row.
        if let Some(slot) = shared.state().slots.get_mut(&character) {
            slot.writing = None;
            if outcome == SaveOutcome::Durable && slot.written.as_ref().is_none_or(|written| written.version < stored) {
                slot.written = Some(Written {
                    version: stored,
                    snapshot: job.snapshot,
                });
            }
        }
        (shared.answer)(answer);
    }
}

/// Writes one snapshot, with retries; what became of it and the version it is stored under.
///
/// Before every attempt after the first, and when the store refuses it as stale, the snapshot is judged again by §4's
/// rule ([`Verdict`]): only the latest claim's newest snapshot is written. When the store refuses that one as stale, a
/// session that claimed the character before it wrote a later version after this session's row was read (the worker
/// had forgotten it by the claim, or its write landed after the read). The snapshot is still the newest state there
/// is, so the worker reads the stored version again and writes the snapshot above it, judging it once more after the
/// read: a refused save is never taken as stored.
async fn write_one(shared: &Shared, job: &SaveJob) -> (SaveOutcome, u64) {
    let character = job.character();
    let failing = shared
        .failing
        .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1));
    if failing.is_ok() {
        tracing::warn!(%character, version = job.version, "a save answered failed on request (saves.fail)");
        return (SaveOutcome::Failed, job.version);
    }
    let mut version = job.version;
    let mut failed = 0;
    let mut refreshed = 0;
    loop {
        let error = match shared.repository.save_character(job.snapshot.clone(), version).await {
            Ok(()) => return (SaveOutcome::Durable, version),
            Err(SaveCharacterError::Stale) => match shared.verdict(job) {
                Verdict::Superseded => return (SaveOutcome::Superseded, version),
                Verdict::TakenOver => {
                    tracing::debug!(%character, version, "a later session's save is stored; this one is dropped");
                    return (SaveOutcome::TakenOver, version);
                }
                Verdict::Write => match refresh(shared, job).await {
                    Ok(Some(stored)) => {
                        refreshed += 1;
                        if refreshed > shared.policy.attempts.max(1) {
                            tracing::error!(%character, version, stored, "the stored version keeps moving: save failed");
                            return (SaveOutcome::Failed, version);
                        }
                        let above = stored.max(version) + 1;
                        tracing::warn!(%character, session = %job.session, version, stored, above,
                            "an older session's save is stored above this session's: written over it");
                        shared.took(character, above);
                        version = above;
                        match shared.verdict(job) {
                            Verdict::Write => continue,
                            Verdict::Superseded => return (SaveOutcome::Superseded, version),
                            Verdict::TakenOver => return (SaveOutcome::TakenOver, version),
                        }
                    }
                    Ok(None) => {
                        tracing::error!(%character, version, "save of a character that is no longer stored");
                        return (SaveOutcome::Failed, version);
                    }
                    Err(error) => SaveCharacterError::Repo(error),
                },
            },
            Err(SaveCharacterError::UnknownCharacter) => {
                tracing::error!(%character, version, "save of a character that is not stored");
                return (SaveOutcome::Failed, version);
            }
            Err(error) => error,
        };
        if let SaveCharacterError::Repo(error @ (RepoError::Unstorable { .. } | RepoError::Corrupt { .. })) = error {
            // The same snapshot would be refused again: a bug, not a passing failure.
            tracing::error!(%character, version, %error, "save refused");
            return (SaveOutcome::Failed, version);
        }
        failed += 1;
        if failed >= shared.policy.attempts.max(1) {
            tracing::error!(%character, version, attempts = failed, %error, "save failed");
            return (SaveOutcome::Failed, version);
        }
        let wait = shared.policy.backoff(failed);
        tracing::warn!(%character, version, attempt = failed, %error, ?wait, "save failed; retrying");
        tokio::time::sleep(wait).await;
        match shared.verdict(job) {
            Verdict::Write => {}
            // A newer snapshot of the session waits: that one is written instead.
            Verdict::Superseded => return (SaveOutcome::Superseded, version),
            Verdict::TakenOver => {
                tracing::warn!(%character, session = %job.session, version,
                    "a newer session took the character during the wait: this save is dropped");
                return (SaveOutcome::TakenOver, version);
            }
        }
    }
}

/// The stored version of `job`'s character, read again; `None` when the character is no longer in its slot.
async fn refresh(shared: &Shared, job: &SaveJob) -> Result<Option<u64>, RepoError> {
    let row = shared.repository.character_in_slot(job.account, job.slot).await?;
    Ok(row.filter(|row| row.id == job.character()).map(|row| row.save_version))
}
