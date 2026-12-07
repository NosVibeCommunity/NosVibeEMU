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
//! - **Barriers** (D156, `docs/spec/economy/durability.md` §6). A joint save of two characters ([`SaveWorker::submit_joint`],
//!   a trade) and a save with realm rows ([`SaveWorker::submit_with`], a bazaar listing, a parcel's claim) are
//!   *barriers*: written in one transaction, both parts or neither, in the order submitted. A barrier occupies the slot
//!   of every character in it: an older waiting snapshot of the same session is superseded by it, a newer one never
//!   supersedes it but **joins** it (its part is replaced by the newer snapshot, the barrier written as a whole). A
//!   barrier whose write failed stays, parked, until it is stored: every later snapshot of either character joins it
//!   and writes it again, so neither side of a trade (nor a character without its realm rows) is ever stored alone,
//!   even when the other player left meanwhile. A later snapshot joins the *last* barrier of its character; a parked
//!   barrier before it is unparked then (as it is when a new barrier queues behind it), so it is written again with
//!   its own parts first and never blocks the ones behind it for good (review R1-2). A claim never drops a barrier: a
//!   newer session enters with its part (the newest state) and the barrier is still written. A barrier with a
//!   character that is no longer stored (deleted) can never be written: it is dropped, its parts answered failed, so
//!   the other character's saves go on alone (review R1-16). Each part is answered ([`SaveAnswer`]); a barrier with
//!   realm rows also tells the realm ([`RealmSink`]: stored, failed and kept, or abandoned).

use crate::config::SavePolicy;
use ids::{AccountId, CharacterId, CharacterSlot, ItemVnum};
use persistence::{CharacterRepository, CharacterSnapshot, RealmWrite, RepoError, SaveCharacterError, SaveJointError};
use realm::{RealmOpId, WriteResult};
use std::collections::hash_map::Entry;
use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::sync::OnceLock;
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

/// Where the answers of a save with realm rows also go: the realm's inbox (`realm::RealmInbound::WriteDone`, never
/// refused). Tests collect them.
pub type RealmSink = Arc<dyn Fn(RealmOpId, WriteResult) + Send + Sync>;

/// A barrier: a joint save, or a save with realm rows (see the module documentation).
#[derive(Clone, Debug)]
struct Barrier {
    /// Its parts: two for a joint save, one with realm rows.
    parts: Vec<SaveJob>,
    /// The realm's operation and rows, for a save with realm rows.
    realm: Option<(RealmOpId, RealmWrite)>,
    /// Whether a task writes it now.
    writing: bool,
    /// Whether it has something new to write: false once a write of it failed (parked), true again when a newer
    /// snapshot joins it.
    fresh: bool,
}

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
    /// The barriers the character is in, not stored yet, in the order submitted.
    barriers: VecDeque<u64>,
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
            barriers: VecDeque::new(),
        }
    }

    /// Whether nothing needs the slot any more: its session let go, nothing waits or is being written, no barrier.
    fn is_idle(&self) -> bool {
        !self.holding && self.waiting.is_none() && !self.in_flight && self.barriers.is_empty()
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
    /// The barriers not stored yet, by number.
    barriers: HashMap<u64, Barrier>,
    /// The last barrier's number.
    next_barrier: u64,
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

    /// Unparks every barrier of `character` before `last` that is not being written: something newer queued behind
    /// them, so they are written again (each with its own parts) instead of blocking it for good.
    fn unpark_before(&mut self, character: CharacterId, last: u64) {
        let Some(slot) = self.slots.get(&character) else {
            return;
        };
        for id in slot.barriers.iter().take_while(|&&id| id != last) {
            if let Some(barrier) = self.barriers.get_mut(id)
                && !barrier.writing
            {
                barrier.fresh = true;
            }
        }
    }

    /// `job` joins barrier `id`: it replaces its character's part (the older part is answered superseded, in
    /// `answers`). Not while the barrier is being written.
    fn join(&mut self, id: u64, job: SaveJob, answers: &mut Vec<(SaveJob, SaveOutcome)>) {
        let Some(barrier) = self.barriers.get_mut(&id) else {
            return;
        };
        if let Some(part) = barrier
            .parts
            .iter_mut()
            .find(|part| part.character() == job.character())
        {
            let older = core::mem::replace(part, job);
            answers.push((older, SaveOutcome::Superseded));
            barrier.fresh = true;
        }
    }

    /// What the task of `character` does next: a barrier it may write now (every other character of it free and at
    /// the same barrier), else its waiting snapshot when it is in no barrier, else nothing. A waiting snapshot newer
    /// than a parked barrier joins it first.
    fn next(&mut self, character: CharacterId, answers: &mut Vec<(SaveJob, SaveOutcome)>) -> Next {
        let Some(slot) = self.slots.get_mut(&character) else {
            return Next::Done;
        };
        if let Some(&last) = slot.barriers.back()
            && self.barriers.get(&last).is_some_and(|barrier| !barrier.writing)
            && let Some(job) = slot.waiting.take()
        {
            self.join(last, job, answers);
            self.unpark_before(character, last);
        }
        let Some(slot) = self.slots.get(&character) else {
            return Next::Done;
        };
        if let Some(&front) = slot.barriers.front() {
            let Some(barrier) = self.barriers.get(&front) else {
                return Next::Done;
            };
            // Being written by another task, or parked: a failed barrier waits for a newer snapshot to join it.
            if barrier.writing || !barrier.fresh {
                return Next::Done;
            }
            let others: Vec<CharacterId> = barrier
                .parts
                .iter()
                .map(SaveJob::character)
                .filter(|&other| other != character)
                .collect();
            let free = others.iter().all(|other| {
                self.slots
                    .get(other)
                    .is_some_and(|slot| !slot.in_flight && slot.barriers.front() == Some(&front))
            });
            if !free {
                return Next::Done;
            }
            for other in &others {
                if let Some(slot) = self.slots.get_mut(other) {
                    slot.in_flight = true;
                }
            }
            if let Some(barrier) = self.barriers.get_mut(&front) {
                barrier.writing = true;
                return Next::Barrier(front, barrier.clone());
            }
            return Next::Done;
        }
        let Some(slot) = self.slots.get_mut(&character) else {
            return Next::Done;
        };
        match slot.waiting.take() {
            Some(job) => {
                slot.writing = Some(Written {
                    version: job.version,
                    snapshot: job.snapshot.clone(),
                });
                Next::Single(Box::new(job))
            }
            None => Next::Done,
        }
    }
}

/// What a writing task does next ([`State::next`]).
enum Next {
    /// Write this snapshot.
    Single(Box<SaveJob>),
    /// Write this barrier (a copy; its number to settle it).
    Barrier(u64, Barrier),
    /// Nothing: end the task.
    Done,
}

struct Shared {
    state: Mutex<State>,
    /// How many of the next saves are answered failed without being written (`saves.fail`, development only).
    failing: AtomicU32,
    idle: Notify,
    repository: Arc<dyn CharacterRepository>,
    policy: SavePolicy,
    answer: AnswerSink,
    /// Where the realm hears of its operations' writes.
    realm: OnceLock<RealmSink>,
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

    /// Tells the realm what became of an operation's write.
    fn tell_realm(&self, op: RealmOpId, result: WriteResult) {
        if let Some(sink) = self.realm.get() {
            sink(op, result);
        }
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
                realm: OnceLock::new(),
            }),
            runtime,
        }
    }

    /// Has the answers of saves with realm rows also go to `sink` (the realm's inbox); set once.
    #[must_use]
    pub fn with_realm(self, sink: RealmSink) -> Self {
        let _ = self.shared.realm.set(sink);
        self
    }

    /// Writes two snapshots in one transaction, both or neither ([`CharacterRepository::save_characters`], D156): a
    /// barrier (see the module documentation). An older waiting snapshot of either is superseded by its part; a part of
    /// a session that is not the latest claim on its character (or let go of it) is answered taken over, and so is
    /// the whole joint save.
    pub fn submit_joint(&self, parts: [SaveJob; 2]) {
        self.submit_barrier(parts.into(), None);
    }

    /// Writes a snapshot with the realm rows of operation `op` in one transaction
    /// ([`CharacterRepository::save_character_with`], D156): a barrier of one part. The realm hears what became of it.
    pub fn submit_with(&self, job: SaveJob, op: RealmOpId, write: RealmWrite) {
        self.submit_barrier(vec![job], Some((op, write)));
    }

    fn submit_barrier(&self, parts: Vec<SaveJob>, realm: Option<(RealmOpId, RealmWrite)>) {
        let mut state = self.shared.state();
        let held = parts.iter().all(|job| {
            state
                .slots
                .get(&job.character())
                .is_some_and(|slot| slot.claim == job.session && slot.holding)
        });
        let distinct = parts.first().map(SaveJob::character) != parts.get(1).map(SaveJob::character);
        if !held || !distinct {
            drop(state);
            tracing::warn!(
                parts = parts.len(),
                "a joint save or a save with realm rows of a session that no longer \
                holds its character was dropped"
            );
            for job in &parts {
                self.shared.answer(job, SaveOutcome::TakenOver);
            }
            if let Some((op, _)) = realm {
                self.shared.tell_realm(op, WriteResult::Abandoned);
            }
            return;
        }
        state.next_barrier += 1;
        let id = state.next_barrier;
        let mut superseded = Vec::new();
        let mut start = Vec::new();
        for job in &parts {
            let character = job.character();
            if let Some(slot) = state.slots.get_mut(&character) {
                slot.highest = slot.highest.max(job.version);
                // The part is newer than the session's waiting snapshot, and holds its state.
                if let Some(older) = slot.waiting.take() {
                    superseded.push(older);
                }
                slot.barriers.push_back(id);
            }
        }
        // One task is enough to write it (it takes the other slot when that one is free); a second one is started only
        // when the first character's task runs already.
        for job in &parts {
            if let Some(slot) = state.slots.get_mut(&job.character())
                && !slot.in_flight
            {
                slot.in_flight = true;
                start.push(job.character());
                break;
            }
        }
        state.active += start.len();
        // A parked barrier ahead of this one is written again first, then this one.
        for job in &parts {
            state.unpark_before(job.character(), id);
        }
        state.barriers.insert(
            id,
            Barrier {
                parts,
                realm,
                writing: false,
                fresh: true,
            },
        );
        drop(state);
        for older in superseded {
            self.shared.answer(&older, SaveOutcome::Superseded);
        }
        for character in start {
            self.runtime.spawn(write(Arc::clone(&self.shared), character));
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
        // A barrier is never dropped: its part is the newest state after a waiting snapshot, and it is still written.
        let last_barrier = slot.barriers.back().copied();
        let barrier_part = last_barrier
            .and_then(|id| state.barriers.get(&id))
            .and_then(|barrier| barrier.parts.iter().find(|part| part.character() == character))
            .map(|part| Written {
                version: part.version,
                snapshot: part.snapshot.clone(),
            });
        let Some(slot) = state.slots.get_mut(&character) else {
            return Claimed {
                floor: 0,
                newer: None,
                newer_stored: false,
            };
        };
        let unstored = dropped
            .as_ref()
            .map(|job| Written {
                version: job.version,
                snapshot: job.snapshot.clone(),
            })
            .or(barrier_part)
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
        // A character in a barrier: the snapshot joins it when its task runs ([`State::next`]); a parked barrier needs
        // a task to be written again.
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

    /// How many instances of `vnums` the snapshots not written yet hold (waiting, or being written), and the realm rows
    /// of the saves not written yet (an item listed, put in a parcel or in the family warehouse: in no snapshot
    /// meanwhile, review R1-11): with the shards' live ones and the store's, every instance there is (the content
    /// service's removal check, D67).
    #[must_use]
    pub fn items_pending(&self, vnums: &[ItemVnum]) -> u64 {
        let count = |snapshot: &CharacterSnapshot| {
            snapshot.items.as_deref().map_or(0, |items| {
                items.iter().filter(|item| vnums.contains(&item.values.vnum)).count() as u64
            })
        };
        let state = self.shared.state();
        let barriers: u64 = state
            .barriers
            .values()
            .map(|barrier| {
                barrier.parts.iter().map(|part| count(&part.snapshot)).sum::<u64>()
                    + barrier
                        .realm
                        .as_ref()
                        .map_or(0, |(_, write)| realm_items(write, vnums))
            })
            .sum();
        barriers
            + state
                .slots
                .values()
                .map(|slot| {
                    slot.waiting.as_ref().map_or(0, |job| count(&job.snapshot))
                        + slot.writing.as_ref().map_or(0, |written| count(&written.snapshot))
                })
                .sum::<u64>()
    }

    /// Whether `character` is held in the world or has a save not settled yet (waiting, being written, or a barrier not
    /// stored): a deletion must wait (review R1-16).
    #[must_use]
    pub fn is_unsettled(&self, character: CharacterId) -> bool {
        self.shared
            .state()
            .slots
            .get(&character)
            .is_some_and(|slot| slot.holding || slot.waiting.is_some() || slot.in_flight || !slot.barriers.is_empty())
    }

    /// Whether no save is being written, waiting, or parked (unwritten barriers count as unfinished).
    #[must_use]
    pub fn is_idle(&self) -> bool {
        let state = self.shared.state();
        state.active == 0 && state.barriers.is_empty()
    }

    /// Waits until no save task is actively writing or waiting, at most until `deadline`; returns `true` only when
    /// everything finished cleanly (`active == 0` and no parked unwritten barriers remain).
    pub async fn drained(&self, deadline: tokio::time::Instant) -> bool {
        loop {
            let notified = self.shared.idle.notified();
            let mut notified = std::pin::pin!(notified);
            notified.as_mut().enable();
            {
                let state = self.shared.state();
                if state.active == 0 {
                    return state.barriers.is_empty();
                }
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return self.is_idle();
            }
        }
    }
}

/// How many instances of `vnums` a save's realm rows hold: a listing's item, a parcel's, the family warehouse's slots
/// it sets (counted whole: a slot already stored counts twice until the save is, which only refuses a removal).
fn realm_items(write: &RealmWrite, vnums: &[ItemVnum]) -> u64 {
    match write {
        RealmWrite::BazaarList(row) => u64::from(vnums.contains(&row.item.vnum)),
        RealmWrite::MailParcelCreate(parcel) => u64::from(vnums.contains(&parcel.item.values.vnum)),
        RealmWrite::Family(persistence::FamilyWriteRow::Stash { slots, .. }) => slots
            .iter()
            .filter_map(|(_, item)| item.as_ref())
            .filter(|stash| vnums.contains(&stash.item.values.vnum))
            .count() as u64,
        _ => 0,
    }
}

/// Writes the snapshots and barriers of `character` one after the other until none waits.
async fn write(shared: Arc<Shared>, character: CharacterId) {
    loop {
        let mut answers = Vec::new();
        let next = {
            let mut state = shared.state();
            let next = state.next(character, &mut answers);
            if matches!(next, Next::Done) {
                if let Some(slot) = state.slots.get_mut(&character) {
                    slot.in_flight = false;
                }
                state.settle(character, shared.policy.remember);
                state.active -= 1;
                let quiet = state.active == 0;
                drop(state);
                for (job, outcome) in &answers {
                    shared.answer(job, *outcome);
                }
                if quiet {
                    shared.idle.notify_waiters();
                }
                return;
            }
            next
        };
        for (job, outcome) in &answers {
            shared.answer(job, *outcome);
        }
        match next {
            Next::Single(job) => write_single(&shared, character, *job).await,
            Next::Barrier(id, barrier) => write_barrier_job(&shared, character, id, barrier).await,
            Next::Done => return,
        }
    }
}

/// Writes one snapshot of `character` and records it.
async fn write_single(shared: &Arc<Shared>, character: CharacterId, job: SaveJob) {
    let (outcome, stored) = write_one(shared, &job).await;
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

/// Writes barrier `id` from the task of `character` (which holds every other slot of it), records and answers it: a
/// stored barrier leaves every slot's queue; a failed one stays parked; the other characters' tasks start again when
/// they have work.
async fn write_barrier_job(shared: &Arc<Shared>, character: CharacterId, id: u64, barrier: Barrier) {
    let result = write_barrier(shared, &barrier).await;
    let stored = result.is_ok();
    // Stored, or never to be (a character of it is gone): it leaves every queue either way.
    let ended = stored || result == Err(BarrierFailed::Gone);
    let mut start = Vec::new();
    {
        let mut state = shared.state();
        if ended {
            state.barriers.remove(&id);
        } else if let Some(parked) = state.barriers.get_mut(&id) {
            parked.writing = false;
            // Parked: a newer snapshot of one of its characters (waiting already, or to come) joins it and writes it.
            parked.fresh = false;
        }
        for (part, version) in barrier.parts.iter().zip(result.as_deref().unwrap_or(&[])) {
            if let Some(slot) = state.slots.get_mut(&part.character()) {
                slot.highest = slot.highest.max(*version);
                if slot.written.as_ref().is_none_or(|written| written.version < *version) {
                    slot.written = Some(Written {
                        version: *version,
                        snapshot: part.snapshot.clone(),
                    });
                }
            }
        }
        for part in &barrier.parts {
            let other = part.character();
            let Some(slot) = state.slots.get_mut(&other) else {
                continue;
            };
            if ended {
                slot.barriers.retain(|&b| b != id);
            }
            if other == character {
                continue;
            }
            slot.in_flight = false;
            // Its own work (a waiting snapshot, its next barrier) goes on in a task of its own; a parked barrier waits
            // for a new snapshot.
            let has_work = slot.waiting.is_some() || (ended && !slot.barriers.is_empty());
            if has_work {
                slot.in_flight = true;
                start.push(other);
            } else {
                state.settle(other, shared.policy.remember);
            }
        }
        state.active += start.len();
    }
    // The realm hears first: its `WriteDone` is in its inbox before the shard releases what the save held (`rc_reg 1`,
    // `rc_buy 1`…), so a request the client sends on seeing it finds the operation final (review R1-7).
    if let Some((op, _)) = &barrier.realm {
        shared.tell_realm(
            *op,
            match result {
                Ok(_) => WriteResult::Stored,
                Err(BarrierFailed::Parked) => WriteResult::Failed,
                Err(BarrierFailed::Gone) => WriteResult::Abandoned,
            },
        );
    }
    for (index, part) in barrier.parts.iter().enumerate() {
        let (outcome, stored_as) = match &result {
            Ok(versions) => (
                SaveOutcome::Durable,
                versions.get(index).copied().unwrap_or(part.version),
            ),
            Err(_) => (SaveOutcome::Failed, part.version),
        };
        shared.answer_stored(part, outcome, stored_as);
    }
    for other in start {
        spawn_writer(Arc::clone(shared), other);
    }
}

/// Starts the writing task of `character` on the current runtime (a plain function: a task that starts another one
/// does not name its own future's type).
fn spawn_writer(shared: Arc<Shared>, character: CharacterId) {
    tokio::spawn(write(shared, character));
}

/// Why a barrier was not stored.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BarrierFailed {
    /// It may be stored later: it stays, parked, until a newer snapshot (or barrier) of its characters comes.
    Parked,
    /// A character of it is no longer stored (deleted): it can never be written, and is dropped.
    Gone,
}

/// Writes a barrier in one transaction, with retries: the versions its parts are stored under, or why it failed. A part
/// the store refuses as stale is written above the stored version (an older session's save landed after the row was
/// read, as for a single save).
async fn write_barrier(shared: &Shared, barrier: &Barrier) -> Result<Vec<u64>, BarrierFailed> {
    let failing = shared
        .failing
        .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1));
    if failing.is_ok() {
        tracing::warn!(
            parts = barrier.parts.len(),
            "a barrier save answered failed on request (saves.fail)"
        );
        return Err(BarrierFailed::Parked);
    }
    let mut versions: Vec<u64> = barrier.parts.iter().map(|part| part.version).collect();
    let mut failed = 0;
    let mut refreshed = 0;
    loop {
        let attempt: Result<(), (Option<usize>, Option<RepoError>)> = match (barrier.parts.as_slice(), &barrier.realm) {
            ([a, b], _) => shared
                .repository
                .save_characters([
                    (a.snapshot.clone(), versions.first().copied().unwrap_or(a.version)),
                    (b.snapshot.clone(), versions.get(1).copied().unwrap_or(b.version)),
                ])
                .await
                .map_err(|error| match error {
                    SaveJointError::Stale(part) => (Some(part), None),
                    SaveJointError::UnknownCharacter(part) => {
                        tracing::error!(part, "a joint save of a character that is not stored: dropped");
                        (None, None)
                    }
                    SaveJointError::Repo(error) => (None, Some(error)),
                }),
            ([job], realm) => {
                let write = realm.as_ref().map(|(_, write)| write.clone()).unwrap_or_default();
                let version = versions.first().copied().unwrap_or(job.version);
                shared
                    .repository
                    .save_character_with(job.snapshot.clone(), version, write)
                    .await
                    .map_err(|error| match error {
                        SaveCharacterError::Stale => (Some(0), None),
                        SaveCharacterError::UnknownCharacter => {
                            tracing::error!("a save with realm rows of a character that is not stored: dropped");
                            (None, None)
                        }
                        SaveCharacterError::Repo(error) => (None, Some(error)),
                    })
            }
            _ => return Err(BarrierFailed::Parked),
        };
        let error = match attempt {
            Ok(()) => return Ok(versions),
            Err((Some(part), _)) => {
                let Some(job) = barrier.parts.get(part) else {
                    return Err(BarrierFailed::Parked);
                };
                match refresh(shared, job).await {
                    Ok(Some(stored)) => {
                        refreshed += 1;
                        if refreshed > shared.policy.attempts.max(1) {
                            tracing::error!(character = %job.character(), "the stored version keeps moving: barrier save failed");
                            return Err(BarrierFailed::Parked);
                        }
                        if let Some(version) = versions.get_mut(part) {
                            *version = stored.max(*version) + 1;
                            shared.took(job.character(), *version);
                        }
                        continue;
                    }
                    Ok(None) => {
                        tracing::error!(character = %job.character(), "a barrier save of a character that is no longer stored: dropped");
                        return Err(BarrierFailed::Gone);
                    }
                    Err(error) => error,
                }
            }
            Err((None, Some(error))) => error,
            // A character of it is not stored (deleted): it never will be.
            Err((None, None)) => return Err(BarrierFailed::Gone),
        };
        if matches!(error, RepoError::Unstorable { .. } | RepoError::Corrupt { .. }) {
            tracing::error!(%error, "barrier save refused");
            return Err(BarrierFailed::Parked);
        }
        failed += 1;
        if failed >= shared.policy.attempts.max(1) {
            tracing::error!(attempts = failed, %error, "barrier save failed: parked until the next snapshot");
            return Err(BarrierFailed::Parked);
        }
        let wait = shared.policy.backoff(failed);
        tracing::warn!(attempt = failed, %error, ?wait, "barrier save failed; retrying");
        tokio::time::sleep(wait).await;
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
