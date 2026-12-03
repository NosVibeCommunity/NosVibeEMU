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
//! - **Presences** (sessions open question 7). A character is *claimed* by the session that holds it in the world
//!   ([`SaveWorker::claim`]). Only that session's snapshots are written: when a new login takes the character while an
//!   older session still saves it (the lobby's bound on a leaving session lapsed), the older session's waiting and
//!   later snapshots are dropped, and the claim returns the highest version the worker ever took for the character,
//!   so the new session's versions start above every version the older one wrote. With the store's version rule
//!   (plan §9) a stale snapshot can then never overwrite a newer one, whatever order the writes land in.

use crate::config::SavePolicy;
use ids::CharacterId;
use persistence::{CharacterRepository, CharacterSnapshot, RepoError, SaveCharacterError};
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::fmt;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::Notify;
use world::SessionId;

/// A snapshot to write.
#[derive(Clone, Debug, PartialEq)]
pub struct SaveJob {
    /// The shard that emitted it: the answer goes back there.
    pub shard: usize,
    /// The session holding the character when it was taken.
    pub session: SessionId,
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
    /// It was not written because a newer state replaces it: a newer snapshot of the same session (written instead),
    /// a newer version already stored, or a newer session that took the character.
    Superseded,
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
    /// What became of it.
    pub outcome: SaveOutcome,
}

/// Where answers go: the host routes them to the shard's inbox (tests collect them).
pub type AnswerSink = Arc<dyn Fn(SaveAnswer) + Send + Sync>;

/// The worker's state of one character.
#[derive(Debug, Default)]
struct Slot {
    /// The session whose snapshots are written; `None` once it released the character.
    owner: Option<SessionId>,
    /// The highest version taken for the character (written, waiting or being written).
    highest: u64,
    /// The snapshot waiting for the one in flight.
    waiting: Option<SaveJob>,
    /// Whether a task is writing the character's snapshots.
    in_flight: bool,
}

impl Slot {
    /// Whether nothing needs the slot any more: no owner, nothing waiting or being written.
    const fn is_idle(&self) -> bool {
        self.owner.is_none() && self.waiting.is_none() && !self.in_flight
    }
}

#[derive(Debug, Default)]
struct State {
    slots: HashMap<CharacterId, Slot>,
    /// Tasks writing.
    active: usize,
}

struct Shared {
    state: Mutex<State>,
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
        (self.answer)(SaveAnswer {
            shard: job.shard,
            session: job.session,
            character: job.character(),
            version: job.version,
            outcome,
        });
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
                idle: Notify::new(),
                repository,
                policy,
                answer,
            }),
            runtime,
        }
    }

    /// `session` takes `character` in the world: from now on only its snapshots are written. A snapshot of another
    /// session still waiting is dropped ([`SaveOutcome::Superseded`]); one being written finishes. Returns the highest
    /// version taken so far for the character (0 when none): the new session's versions must start above it.
    pub fn claim(&self, character: CharacterId, session: SessionId) -> u64 {
        let mut state = self.shared.state();
        let slot = state.slots.entry(character).or_default();
        slot.owner = Some(session);
        let dropped = slot.waiting.take_if(|job| job.session != session);
        let highest = slot.highest;
        drop(state);
        if let Some(job) = dropped {
            tracing::warn!(%character, %session, superseded = %job.session, version = job.version,
                "a newer session took the character: an older session's save was dropped");
            self.shared.answer(&job, SaveOutcome::Superseded);
        }
        highest
    }

    /// `session` let go of `character` (it left the world, or never entered). Its snapshots already taken are still
    /// written; the worker forgets the character once they are.
    pub fn release(&self, character: CharacterId, session: SessionId) {
        let mut state = self.shared.state();
        if let Entry::Occupied(mut slot) = state.slots.entry(character) {
            if slot.get().owner == Some(session) {
                slot.get_mut().owner = None;
            }
            if slot.get().is_idle() {
                slot.remove();
            }
        }
    }

    /// Takes a snapshot to write. A snapshot of a session that does not hold the character is answered
    /// [`SaveOutcome::Superseded`] at once.
    pub fn submit(&self, job: SaveJob) {
        let character = job.character();
        let mut state = self.shared.state();
        let owned = state
            .slots
            .get(&character)
            .is_some_and(|slot| slot.owner == Some(job.session));
        if !owned {
            drop(state);
            tracing::warn!(%character, session = %job.session, version = job.version,
                "a save of a session that no longer holds the character was dropped");
            self.shared.answer(&job, SaveOutcome::Superseded);
            return;
        }
        let slot = state.slots.entry(character).or_default();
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
            let job = state.slots.get_mut(&character).and_then(|slot| slot.waiting.take());
            if job.is_none() {
                if let Entry::Occupied(mut slot) = state.slots.entry(character) {
                    slot.get_mut().in_flight = false;
                    if slot.get().is_idle() {
                        slot.remove();
                    }
                }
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
        let outcome = write_one(&shared, &job).await;
        shared.answer(&job, outcome);
    }
}

/// Writes one snapshot, with retries.
async fn write_one(shared: &Shared, job: &SaveJob) -> SaveOutcome {
    let character = job.character();
    let mut failed = 0;
    loop {
        match shared
            .repository
            .save_character(job.snapshot.clone(), job.version)
            .await
        {
            Ok(()) => return SaveOutcome::Durable,
            Err(SaveCharacterError::Stale) => {
                tracing::debug!(%character, version = job.version, "a newer save is stored; this one is dropped");
                return SaveOutcome::Superseded;
            }
            Err(SaveCharacterError::UnknownCharacter) => {
                tracing::error!(%character, version = job.version, "save of a character that is not stored");
                return SaveOutcome::Failed;
            }
            Err(SaveCharacterError::Repo(error @ (RepoError::Unstorable { .. } | RepoError::Corrupt { .. }))) => {
                // The same snapshot would be refused again: a bug, not a passing failure.
                tracing::error!(%character, version = job.version, %error, "save refused");
                return SaveOutcome::Failed;
            }
            Err(SaveCharacterError::Repo(error)) => {
                failed += 1;
                if failed >= shared.policy.attempts.max(1) {
                    tracing::error!(%character, version = job.version, attempts = failed, %error, "save failed");
                    return SaveOutcome::Failed;
                }
                let wait = shared.policy.backoff(failed);
                tracing::warn!(%character, version = job.version, attempt = failed, %error, ?wait, "save failed; retrying");
                tokio::time::sleep(wait).await;
                let newer = shared
                    .state()
                    .slots
                    .get(&character)
                    .is_some_and(|slot| slot.waiting.is_some());
                if newer {
                    // A newer snapshot of the session waits: write that one instead.
                    return SaveOutcome::Superseded;
                }
            }
        }
    }
}
