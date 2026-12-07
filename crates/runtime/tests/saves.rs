//! The save worker (`docs/spec/world/saves.md` §3–4): one write per character at a time, the newest snapshot wins,
//! retries, and a newer session's claim that keeps an older session's late saves from overwriting its own.

use ids::{AccountId, CharacterId, CharacterSlot, MapId};
use persistence::{
    Character, CharacterRepository, CharacterSnapshot, CreateCharacterError, NewCharacter, Position, RealmWrite,
    ReplaceAccount, ReplaceCharactersError, Replaced, RepoError, RepoFuture, SaveCharacterError, SaveJointError,
    StartingValues, Timestamp,
};
use runtime::SavePolicy;
use runtime::saves::{Claimed, SaveAnswer, SaveJob, SaveOutcome, SaveWorker, Written};
use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Semaphore;
use world::SessionId;

const HERO: CharacterId = CharacterId::new(7);
/// The other side of a joint save.
const MATE: CharacterId = CharacterId::new(8);
const OLD: SessionId = SessionId::new(1);
const NEW: SessionId = SessionId::new(2);
const THIRD: SessionId = SessionId::new(3);

/// How a scripted write ends.
#[derive(Clone, Copy, Debug)]
enum Fail {
    /// A failure of the database (a stand-in: `DatabaseError` cannot be made outside `persistence`; the worker
    /// retries every repository error but an unstorable value and a corrupt row).
    Passing,
    /// A value that does not fit its column.
    Unstorable,
}

#[derive(Default)]
struct Stored {
    /// Version and column of each character, with the version rule of `save_character`.
    rows: HashMap<CharacterId, (u64, u16)>,
    /// Every write attempted: version and column, in order.
    attempts: Vec<(u64, u16)>,
    /// How the next writes end (they succeed once the script is empty).
    script: VecDeque<Fail>,
    /// Writes started, held or not.
    started: usize,
    /// Reads of the character's row.
    reads: usize,
    /// Joint saves stored.
    joint: usize,
    /// The realm rows stored with a character's save, in order.
    realm: Vec<(CharacterId, RealmWrite)>,
}

/// A character store whose writes can be held (a write waits for a permit of `gate`; a read, for one of `reads`) and
/// made to fail.
struct FakeStore {
    stored: Mutex<Stored>,
    gate: Semaphore,
    read_gate: Semaphore,
}

impl FakeStore {
    fn new(open: bool) -> Arc<Self> {
        let store = Self {
            stored: Mutex::new(Stored::default()),
            gate: Semaphore::new(if open { Semaphore::MAX_PERMITS } else { 0 }),
            read_gate: Semaphore::new(Semaphore::MAX_PERMITS),
        };
        store.stored.lock().unwrap().rows.insert(HERO, (0, 0));
        store.stored.lock().unwrap().rows.insert(MATE, (0, 0));
        Arc::new(store)
    }

    fn row(&self) -> (u64, u16) {
        self.stored.lock().unwrap().rows[&HERO]
    }

    fn attempts(&self) -> Vec<(u64, u16)> {
        self.stored.lock().unwrap().attempts.clone()
    }

    fn fail_next(&self, fails: &[Fail]) {
        self.stored.lock().unwrap().script.extend(fails);
    }
}

impl CharacterRepository for FakeStore {
    fn list_characters(&self, _: AccountId) -> RepoFuture<'_, Vec<Character>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn character_in_slot(&self, account: AccountId, slot: CharacterSlot) -> RepoFuture<'_, Option<Character>> {
        Box::pin(async move {
            self.stored.lock().unwrap().reads += 1;
            self.read_gate.acquire().await.unwrap().forget();
            let row = self.stored.lock().unwrap().rows.get(&HERO).copied();
            Ok(row.map(|(version, x)| {
                let starting = StartingValues::adventurer();
                let mut stats = starting.stats;
                stats.position.x = x;
                Character {
                    id: HERO,
                    account,
                    slot,
                    name: persistence::CharacterName::new("Hero").unwrap(),
                    class: ids::Class::Adventurer,
                    gender: ids::Gender::Male,
                    hair_style: ids::HairStyle::new(0),
                    hair_color: ids::HairColor::new(0),
                    stats,
                    items: Vec::new(),
                    mates: Vec::new(),
                    save_version: version,
                }
            }))
        })
    }

    fn create_character(&self, _: NewCharacter) -> RepoFuture<'_, Character, CreateCharacterError> {
        Box::pin(async { Err(CreateCharacterError::from(RepoError::UnknownAccount)) })
    }

    fn delete_character(
        &self,
        _: AccountId,
        _: CharacterSlot,
        _: persistence::Timestamp,
    ) -> RepoFuture<'_, Option<CharacterId>> {
        Box::pin(async { Ok(None) })
    }

    fn save_character(&self, snapshot: CharacterSnapshot, version: u64) -> RepoFuture<'_, (), SaveCharacterError> {
        Box::pin(async move {
            self.stored.lock().unwrap().started += 1;
            self.gate.acquire().await.unwrap().forget();
            let x = snapshot.stats.position.x;
            let mut stored = self.stored.lock().unwrap();
            stored.attempts.push((version, x));
            match stored.script.pop_front() {
                Some(Fail::Passing) => return Err(RepoError::LauncherCodeTaken.into()),
                Some(Fail::Unstorable) => {
                    return Err(RepoError::Unstorable {
                        column: "characters.gold",
                    }
                    .into());
                }
                None => {}
            }
            let Some(row) = stored.rows.get_mut(&snapshot.id) else {
                return Err(SaveCharacterError::UnknownCharacter);
            };
            if version <= row.0 {
                return Err(SaveCharacterError::Stale);
            }
            *row = (version, x);
            Ok(())
        })
    }

    fn save_characters(&self, parts: [(CharacterSnapshot, u64); 2]) -> RepoFuture<'_, (), SaveJointError> {
        Box::pin(async move {
            self.stored.lock().unwrap().started += 1;
            self.gate.acquire().await.unwrap().forget();
            let mut stored = self.stored.lock().unwrap();
            for (snapshot, version) in &parts {
                stored.attempts.push((*version, snapshot.stats.position.x));
            }
            match stored.script.pop_front() {
                Some(Fail::Passing) => return Err(RepoError::LauncherCodeTaken.into()),
                Some(Fail::Unstorable) => {
                    return Err(RepoError::Unstorable {
                        column: "characters.gold",
                    }
                    .into());
                }
                None => {}
            }
            for (part, (snapshot, version)) in parts.iter().enumerate() {
                let Some(row) = stored.rows.get(&snapshot.id) else {
                    return Err(SaveJointError::UnknownCharacter(part));
                };
                if *version <= row.0 {
                    return Err(SaveJointError::Stale(part));
                }
            }
            for (snapshot, version) in &parts {
                stored.rows.insert(snapshot.id, (*version, snapshot.stats.position.x));
            }
            stored.joint += 1;
            Ok(())
        })
    }

    fn save_character_with(
        &self,
        snapshot: CharacterSnapshot,
        version: u64,
        write: RealmWrite,
    ) -> RepoFuture<'_, (), SaveCharacterError> {
        Box::pin(async move {
            let id = snapshot.id;
            self.save_character(snapshot, version).await?;
            self.stored.lock().unwrap().realm.push((id, write));
            Ok(())
        })
    }

    fn replace_characters(
        &self,
        _: ReplaceAccount,
        _: Vec<NewCharacter>,
        _: u64,
        _: Timestamp,
    ) -> RepoFuture<'_, Replaced, ReplaceCharactersError> {
        Box::pin(async { Err(RepoError::UnknownAccount.into()) })
    }

    fn count_on_maps<'a>(&'a self, _: &'a [MapId]) -> RepoFuture<'a, Vec<(MapId, u64)>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

/// A worker on a fake store, its answers collected.
struct Bench {
    store: Arc<FakeStore>,
    worker: SaveWorker,
    answers: Arc<Mutex<Vec<SaveAnswer>>>,
}

fn bench(runtime: &tokio::runtime::Runtime, open: bool, policy: SavePolicy) -> Bench {
    let store = FakeStore::new(open);
    let answers = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&answers);
    let worker = SaveWorker::new(
        Arc::clone(&store) as Arc<dyn CharacterRepository>,
        policy,
        runtime.handle().clone(),
        Arc::new(move |answer| sink.lock().unwrap().push(answer)),
    );
    Bench { store, worker, answers }
}

/// Retries without waiting long; a character is forgotten as soon as its saves are answered.
const FAST: SavePolicy = SavePolicy {
    attempts: 4,
    first_backoff: Duration::from_millis(1),
    max_backoff: Duration::from_millis(4),
    remember: Duration::ZERO,
};

/// `FAST`, remembering a character for a minute after its last save.
const REMEMBER: SavePolicy = SavePolicy {
    remember: Duration::from_secs(60),
    ..FAST
};

/// A retry wait long enough for something to happen during it.
const SLOW: SavePolicy = SavePolicy {
    attempts: 4,
    first_backoff: Duration::from_millis(200),
    max_backoff: Duration::from_millis(200),
    remember: Duration::ZERO,
};

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_time()
        .build()
        .unwrap()
}

/// A snapshot of the hero standing in column `x`, from `session`, version `version`.
fn job(session: SessionId, version: u64, x: u16) -> SaveJob {
    let mut stats = StartingValues::adventurer().stats;
    stats.position = Position {
        map: MapId::new(1),
        x,
        y: 1,
    };
    SaveJob {
        shard: 0,
        session,
        account: AccountId::new(1),
        slot: CharacterSlot::new(0),
        version,
        snapshot: CharacterSnapshot::of_stats(HERO, stats),
    }
}

impl Bench {
    /// The answers so far, as (version, outcome).
    fn answers(&self) -> Vec<(u64, SaveOutcome)> {
        self.answers
            .lock()
            .unwrap()
            .iter()
            .map(|a| (a.version, a.outcome))
            .collect()
    }

    /// Waits until nothing is written or waits, asserting no parked barriers remain.
    fn drain(&self, runtime: &tokio::runtime::Runtime) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        assert!(
            runtime.block_on(self.worker.drained(deadline)),
            "the worker did not drain"
        );
    }

    /// Waits until active writes stop with at least one parked barrier still unwritten (PR #20 review).
    fn wait_parked(&self, runtime: &tokio::runtime::Runtime) {
        let deadline = tokio::time::Instant::now() + Duration::from_secs(10);
        assert!(
            !runtime.block_on(self.worker.drained(deadline)),
            "a parked barrier must not report cleanly drained"
        );
        assert!(!self.worker.is_idle(), "a parked barrier must not report idle");
    }

    /// Waits until `n` writes were attempted.
    fn attempted(&self, n: usize) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while self.store.attempts().len() < n {
            assert!(std::time::Instant::now() < deadline, "{:?}", self.store.attempts());
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Waits until `n` writes started (held or not).
    fn started(&self, n: usize) {
        let deadline = std::time::Instant::now() + Duration::from_secs(10);
        while self.store.stored.lock().unwrap().started < n {
            assert!(std::time::Instant::now() < deadline, "no write started");
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The answers so far, as (version, stored, outcome).
    fn answers_stored(&self) -> Vec<(u64, u64, SaveOutcome)> {
        self.answers
            .lock()
            .unwrap()
            .iter()
            .map(|a| (a.version, a.stored, a.outcome))
            .collect()
    }

    /// Lets one held write through.
    fn release_one(&self) {
        self.store.gate.add_permits(1);
    }
}

#[test]
fn a_save_is_written_and_answered() {
    let rt = runtime();
    let b = bench(&rt, true, FAST);
    b.worker.claim(HERO, OLD, 0);
    b.worker.submit(job(OLD, 1, 10));
    b.drain(&rt);
    assert_eq!(b.store.row(), (1, 10));
    assert_eq!(b.answers(), [(1, SaveOutcome::Durable)]);
}

/// Plan, "Persistence": at most one save per character at a time, a newer snapshot replacing a queued one.
#[test]
fn one_write_at_a_time_and_the_newest_waiting_snapshot_wins() {
    let rt = runtime();
    let b = bench(&rt, false, FAST);
    b.worker.claim(HERO, OLD, 0);
    b.worker.submit(job(OLD, 1, 10));
    b.started(1);
    b.worker.submit(job(OLD, 2, 20));
    b.worker.submit(job(OLD, 3, 30));
    // Version 2 never waited alone long enough to be written.
    assert_eq!(b.answers(), [(2, SaveOutcome::Superseded)]);
    b.release_one();
    b.attempted(1);
    b.release_one();
    b.drain(&rt);
    assert_eq!(b.store.attempts(), [(1, 10), (3, 30)]);
    assert_eq!(b.store.row(), (3, 30));
    assert_eq!(
        b.answers(),
        [
            (2, SaveOutcome::Superseded),
            (1, SaveOutcome::Durable),
            (3, SaveOutcome::Durable)
        ]
    );
}

#[test]
fn a_failing_write_is_retried() {
    let rt = runtime();
    let b = bench(&rt, true, FAST);
    b.store.fail_next(&[Fail::Passing, Fail::Passing]);
    b.worker.claim(HERO, OLD, 0);
    b.worker.submit(job(OLD, 1, 10));
    b.drain(&rt);
    assert_eq!(b.store.attempts(), [(1, 10); 3]);
    assert_eq!(b.answers(), [(1, SaveOutcome::Durable)]);
}

#[test]
fn a_write_failing_every_attempt_fails() {
    let rt = runtime();
    let b = bench(&rt, true, FAST);
    b.store.fail_next(&[Fail::Passing; 4]);
    b.worker.claim(HERO, OLD, 0);
    b.worker.submit(job(OLD, 1, 10));
    b.drain(&rt);
    assert_eq!(b.store.attempts().len(), 4, "FAST allows 4 attempts");
    assert_eq!(b.store.row(), (0, 0));
    assert_eq!(b.answers(), [(1, SaveOutcome::Failed)]);
}

#[test]
fn a_value_that_does_not_fit_is_not_retried() {
    let rt = runtime();
    let b = bench(&rt, true, FAST);
    b.store.fail_next(&[Fail::Unstorable]);
    b.worker.claim(HERO, OLD, 0);
    b.worker.submit(job(OLD, 1, 10));
    b.drain(&rt);
    assert_eq!(b.store.attempts().len(), 1);
    assert_eq!(b.answers(), [(1, SaveOutcome::Failed)]);
}

#[test]
fn a_newer_snapshot_replaces_one_being_retried() {
    let rt = runtime();
    // A long backoff, so the newer snapshot arrives during the wait.
    let b = bench(&rt, true, SLOW);
    b.store.fail_next(&[Fail::Passing]);
    b.worker.claim(HERO, OLD, 0);
    b.worker.submit(job(OLD, 1, 10));
    b.attempted(1);
    b.worker.submit(job(OLD, 2, 20));
    b.drain(&rt);
    assert_eq!(b.store.attempts(), [(1, 10), (2, 20)]);
    assert_eq!(b.store.row(), (2, 20));
    assert_eq!(b.answers(), [(1, SaveOutcome::Superseded), (2, SaveOutcome::Durable)]);
}

/// The lobby read the row at version 1 while an older session's save was still being written; that save landed
/// (version 5) and the worker forgot the older session before this one claimed the character, so this session numbers
/// from 1. Its save is refused as stale, yet it is the newest state there is: the worker reads the stored version
/// again under the claim and writes the snapshot above it, and says so.
#[test]
fn an_owners_save_refused_as_stale_is_written_over_the_older_sessions_save() {
    let rt = runtime();
    let b = bench(&rt, true, FAST);
    b.store.stored.lock().unwrap().rows.insert(HERO, (5, 50));
    assert_eq!(b.worker.claim(HERO, NEW, 1).floor, 0, "the older session is forgotten");
    b.worker.submit(job(NEW, 2, 10));
    b.drain(&rt);
    assert_eq!(b.store.attempts(), [(2, 10), (6, 10)]);
    assert_eq!(b.store.row(), (6, 10));
    assert_eq!(
        b.answers_stored(),
        [(2, 6, SaveOutcome::Durable)],
        "durable, stored under 6: the session numbers above it"
    );
}

/// Council E1: the same race, when the session's save is its final one and its session let go (the exit releases the
/// claim in the step that submits the final save). It is still the latest claim's newest state: written above the
/// stored version, never answered as stored without being written.
#[test]
fn a_stale_final_save_of_a_session_that_let_go_is_written_above() {
    let rt = runtime();
    let b = bench(&rt, true, FAST);
    b.store.stored.lock().unwrap().rows.insert(HERO, (5, 50));
    assert_eq!(b.worker.claim(HERO, NEW, 1).floor, 0, "the older session is forgotten");
    b.worker.submit(job(NEW, 2, 10));
    b.worker.release(HERO, NEW);
    b.drain(&rt);
    assert_eq!(b.store.attempts(), [(2, 10), (6, 10)]);
    assert_eq!(b.store.row(), (6, 10), "the final position is stored");
    assert_eq!(b.answers_stored(), [(2, 6, SaveOutcome::Durable)]);
}

/// A stale save of a session after a later session claimed the character (and let go of it again, with nothing
/// saved): the later claim decides, not who holds the character now. Dropped without a read, and answered as not
/// written.
#[test]
fn a_stale_save_after_a_later_claim_is_taken_over_without_a_read() {
    let rt = runtime();
    let b = bench(&rt, false, FAST);
    b.store.stored.lock().unwrap().rows.insert(HERO, (5, 50));
    b.worker.claim(HERO, OLD, 0);
    b.worker.submit(job(OLD, 5, 10)); // held
    b.started(1);
    b.worker.release(HERO, OLD);
    let claimed = b.worker.claim(HERO, NEW, 5);
    // The write in flight is handed over though its number is not above the row read; it is never stored (below), so
    // the floor is above the row: the new session counts itself as unsaved and writes that state itself (review of
    // PR #5: an inherited position must not be taken as stored).
    assert_eq!((claimed.floor, claimed.newer_stored), (6, false));
    assert_eq!(
        claimed.newer.map(|state| state.snapshot),
        Some(job(OLD, 5, 10).snapshot)
    );
    b.worker.release(HERO, NEW);
    b.release_one();
    b.drain(&rt);
    assert_eq!(b.store.row(), (5, 50));
    assert_eq!(b.answers(), [(5, SaveOutcome::TakenOver)]);
    assert_eq!(b.store.stored.lock().unwrap().reads, 0);
}

/// A takeover while the newest save waits for its refresh: judged again after the read, it is dropped, not written
/// over the new session's state.
#[test]
fn a_takeover_during_the_refresh_drops_the_save() {
    let rt = runtime();
    let b = bench(&rt, true, FAST);
    b.store.read_gate.forget_permits(Semaphore::MAX_PERMITS);
    b.store.stored.lock().unwrap().rows.insert(HERO, (5, 50));
    b.worker.claim(HERO, NEW, 1);
    b.worker.submit(job(NEW, 2, 10));
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while b.store.stored.lock().unwrap().reads == 0 {
        assert!(std::time::Instant::now() < deadline, "no read started");
        std::thread::sleep(Duration::from_millis(1));
    }
    // The save is handed over (it is the newest state) and, unstored, puts the floor above the row read: the third
    // session writes it itself.
    let claimed = b.worker.claim(HERO, THIRD, 5);
    assert_eq!((claimed.floor, claimed.newer_stored), (6, false));
    assert_eq!(
        claimed.newer.map(|state| state.snapshot),
        Some(job(NEW, 2, 10).snapshot)
    );
    b.store.read_gate.add_permits(1);
    b.drain(&rt);
    assert_eq!(b.store.attempts(), [(2, 10)]);
    assert_eq!(b.store.row(), (5, 50));
    assert_eq!(b.answers(), [(2, SaveOutcome::TakenOver)]);
}

/// A takeover while the old session's save waits out a retry: the old save is dropped, not written over the new
/// session's state.
#[test]
fn a_takeover_during_a_retry_wait_drops_the_old_sessions_save() {
    let rt = runtime();
    let b = bench(&rt, true, SLOW);
    b.store.fail_next(&[Fail::Passing]);
    b.worker.claim(HERO, OLD, 0);
    b.worker.submit(job(OLD, 1, 10));
    b.attempted(1);
    b.worker.claim(HERO, NEW, 0);
    b.drain(&rt);
    assert_eq!(b.store.attempts(), [(1, 10)], "no retry for a session taken over");
    assert_eq!(b.answers(), [(1, SaveOutcome::TakenOver)]);
}

/// Council E4: the same when the new session let go again before the wait ended (it left with nothing to save): the
/// later claim still stands, and the old snapshot is not written over what the new session read.
#[test]
fn a_takeover_that_let_go_during_a_retry_wait_still_drops_the_old_save() {
    let rt = runtime();
    let b = bench(&rt, true, SLOW);
    b.store.fail_next(&[Fail::Passing]);
    b.worker.claim(HERO, OLD, 0);
    b.worker.submit(job(OLD, 1, 10));
    b.attempted(1);
    b.worker.claim(HERO, NEW, 0);
    b.worker.release(HERO, NEW);
    b.drain(&rt);
    assert_eq!(b.store.attempts(), [(1, 10)], "no retry for a session taken over");
    assert_eq!(b.answers(), [(1, SaveOutcome::TakenOver)]);
}

/// An ordinary leave is not a takeover: the final save goes on being retried.
#[test]
fn retries_go_on_after_an_ordinary_leave() {
    let rt = runtime();
    let b = bench(&rt, true, FAST);
    b.store.fail_next(&[Fail::Passing]);
    b.worker.claim(HERO, OLD, 0);
    b.worker.submit(job(OLD, 1, 10));
    b.worker.release(HERO, OLD);
    b.drain(&rt);
    assert_eq!(b.store.attempts(), [(1, 10), (1, 10)]);
    assert_eq!(b.answers(), [(1, SaveOutcome::Durable)]);
}

/// Sessions open question 7: the lobby's wait for a leaving session lapsed while its final save still waits behind a
/// slow write; the account signs in again and a new session takes the character. The old session's waiting and later
/// snapshots are dropped, and the new session's first version is above everything the old one wrote, so the old
/// write that lands late cannot overwrite the new state.
#[test]
fn a_newer_session_takes_the_character_over() {
    let rt = runtime();
    let b = bench(&rt, false, FAST);
    assert_eq!(b.worker.claim(HERO, OLD, 0).floor, 0);
    b.worker.submit(job(OLD, 5, 10)); // held in flight
    b.started(1);
    b.worker.submit(job(OLD, 6, 11)); // the final save, waiting behind it
    let claimed = b.worker.claim(HERO, NEW, 0);
    let highest = claimed.floor;
    assert_eq!(
        highest, 6,
        "the new session starts above every version the old one took"
    );
    // The dropped final save's state goes with the new session, which saves it itself (council round 3).
    assert_eq!(
        (claimed.newer, claimed.newer_stored),
        (
            Some(Written {
                version: 6,
                snapshot: job(OLD, 6, 11).snapshot
            }),
            false
        )
    );
    b.worker.submit(job(OLD, 7, 12)); // a late save of the old session
    b.worker.submit(job(NEW, highest + 1, 99));
    assert_eq!(b.answers(), [(6, SaveOutcome::TakenOver), (7, SaveOutcome::TakenOver)]);
    // The old write lands first, then the new one.
    b.release_one();
    b.release_one();
    b.drain(&rt);
    assert_eq!(b.store.attempts(), [(5, 10), (7, 99)]);
    assert_eq!(b.store.row(), (7, 99));
}

/// The same takeover when the old write lands after the new one: the version rule refuses it.
#[test]
fn an_old_write_landing_late_is_refused_by_the_version_rule() {
    let rt = runtime();
    let b = bench(&rt, true, FAST);
    b.worker.claim(HERO, OLD, 0);
    b.worker.submit(job(OLD, 3, 10));
    b.drain(&rt);
    let highest = b.worker.claim(HERO, NEW, 0).floor;
    b.worker.submit(job(NEW, highest + 1, 99));
    b.drain(&rt);
    // Whatever the old session still had in hand, written directly, is older.
    let late = rt.block_on(b.store.save_character(job(OLD, 3, 12).snapshot, 3));
    assert!(matches!(late, Err(SaveCharacterError::Stale)));
    assert_eq!(b.store.row(), (4, 99));
}

#[test]
fn a_character_let_go_is_forgotten_once_written() {
    let rt = runtime();
    let b = bench(&rt, true, FAST);
    b.worker.claim(HERO, OLD, 0);
    b.worker.submit(job(OLD, 4, 10));
    b.worker.release(HERO, OLD);
    b.drain(&rt);
    assert_eq!(
        b.store.row(),
        (4, 10),
        "a save taken before the release is still written"
    );
    // Nothing is kept (`remember` is zero here): the next session starts from the stored version alone.
    assert_eq!(
        b.worker.claim(HERO, NEW, 0),
        Claimed {
            floor: 0,
            newer: None,
            newer_stored: false
        }
    );
    // A save of a session that let go is dropped.
    b.worker.submit(job(OLD, 5, 11));
    assert_eq!(b.answers().last(), Some(&(5, SaveOutcome::TakenOver)));
}

/// Council E2: the lobby read the row (version 0) before the older session's last save landed (version 4). The worker
/// remembers what it wrote: the new session's claim hands it over, so the character enters as saved and numbers its
/// saves above it; a session that read the row after the write gets nothing more.
#[test]
fn a_claim_after_a_write_landed_hands_over_the_written_state() {
    let rt = runtime();
    let b = bench(&rt, true, REMEMBER);
    b.worker.claim(HERO, OLD, 0);
    b.worker.submit(job(OLD, 4, 10));
    b.worker.release(HERO, OLD);
    b.drain(&rt);
    let claimed = b.worker.claim(HERO, NEW, 0);
    assert_eq!(claimed.floor, 4);
    assert_eq!(
        claimed.newer,
        Some(Written {
            version: 4,
            snapshot: job(OLD, 4, 10).snapshot
        })
    );
    b.worker.release(HERO, NEW);
    assert_eq!(b.worker.claim(HERO, THIRD, 4).newer, None, "the row read is as new");
}

/// Council round 3: a new session claims the character while the old session's write is in flight (it may already
/// be committed, the worker has not recorded it yet). The claim hands over the snapshot being written, so the new
/// session does not enter with the older row and later write that older position over it.
#[test]
fn a_claim_during_a_write_hands_over_the_snapshot_being_written() {
    let rt = runtime();
    let b = bench(&rt, false, REMEMBER);
    b.worker.claim(HERO, OLD, 1);
    b.worker.submit(job(OLD, 2, 10));
    b.worker.release(HERO, OLD);
    b.started(1);
    let claimed = b.worker.claim(HERO, NEW, 1);
    assert_eq!(claimed.floor, 2);
    assert_eq!(
        claimed.newer,
        Some(Written {
            version: 2,
            snapshot: job(OLD, 2, 10).snapshot
        })
    );
    assert!(
        !claimed.newer_stored,
        "still being written: the session saves it itself"
    );
    b.release_one();
    b.drain(&rt);
    assert_eq!(b.store.row(), (2, 10));
    // Once recorded, the written state is handed over as before.
    b.worker.release(HERO, NEW);
    let claimed = b.worker.claim(HERO, THIRD, 1);
    assert_eq!(
        (claimed.newer.map(|w| w.version), claimed.newer_stored),
        (Some(2), true)
    );
}

/// Review of PR #5: a write renumbered above a refusal (the session read version 1, the row holds 5, so its save 2 is
/// written as 6) is still in flight when the session's final save 3 waits behind it and a new session claims the
/// character, having read version 5. The claim orders the old session's states by when they were taken, not by their
/// numbers: the dropped final save is the newest, and goes with the new session.
#[test]
fn a_claim_hands_over_the_newest_state_even_after_a_renumbered_write() {
    let rt = runtime();
    let b = bench(&rt, false, FAST);
    b.store.stored.lock().unwrap().rows.insert(HERO, (5, 50));
    b.worker.claim(HERO, OLD, 1);
    b.worker.submit(job(OLD, 2, 10));
    b.release_one(); // version 2 is refused as stale; written again as 6, held
    b.started(2);
    b.worker.submit(job(OLD, 3, 30)); // the final save, waiting behind it
    let claimed = b.worker.claim(HERO, NEW, 5);
    assert_eq!(claimed.floor, 6);
    assert_eq!(
        (claimed.newer, claimed.newer_stored),
        (
            Some(Written {
                version: 3,
                snapshot: job(OLD, 3, 30).snapshot
            }),
            false
        ),
        "the final save, though numbered below the row read"
    );
    b.release_one();
    b.drain(&rt);
    assert_eq!(b.store.attempts(), [(2, 10), (6, 10)]);
    assert_eq!(
        b.answers_stored(),
        [(3, 3, SaveOutcome::TakenOver), (2, 6, SaveOutcome::Durable)]
    );
}

/// The same renumbered write with nothing behind it: the claim hands it over under the version it is written as.
#[test]
fn a_claim_during_a_renumbered_write_hands_it_over() {
    let rt = runtime();
    let b = bench(&rt, false, FAST);
    b.store.stored.lock().unwrap().rows.insert(HERO, (5, 50));
    b.worker.claim(HERO, OLD, 1);
    b.worker.submit(job(OLD, 2, 10));
    b.worker.release(HERO, OLD);
    b.release_one();
    b.started(2);
    let claimed = b.worker.claim(HERO, NEW, 5);
    assert_eq!(
        (claimed.newer, claimed.newer_stored),
        (
            Some(Written {
                version: 6,
                snapshot: job(OLD, 2, 10).snapshot
            }),
            false
        )
    );
    b.release_one();
    b.drain(&rt);
    assert_eq!(b.store.row(), (6, 10));
}

/// `job`, of `character`.
fn job_of(character: CharacterId, session: SessionId, version: u64, x: u16) -> SaveJob {
    let mut job = job(session, version, x);
    job.snapshot.id = character;
    job
}

/// What the realm was told, in order.
type Told = Arc<Mutex<Vec<(realm::RealmOpId, realm::WriteResult)>>>;

/// A bench whose realm answers are collected too.
fn realm_bench(runtime: &tokio::runtime::Runtime, policy: SavePolicy) -> (Bench, Told) {
    let store = FakeStore::new(true);
    let answers = Arc::new(Mutex::new(Vec::new()));
    let sink = Arc::clone(&answers);
    let told = Arc::new(Mutex::new(Vec::new()));
    let realm_sink = Arc::clone(&told);
    let worker = SaveWorker::new(
        Arc::clone(&store) as Arc<dyn CharacterRepository>,
        policy,
        runtime.handle().clone(),
        Arc::new(move |answer| sink.lock().unwrap().push(answer)),
    )
    .with_realm(Arc::new(move |op, result| {
        realm_sink.lock().unwrap().push((op, result))
    }));
    (Bench { store, worker, answers }, told)
}

impl Bench {
    /// The answers so far, as (character, version, outcome).
    fn answers_of(&self) -> Vec<(CharacterId, u64, SaveOutcome)> {
        self.answers
            .lock()
            .unwrap()
            .iter()
            .map(|a| (a.character, a.version, a.outcome))
            .collect()
    }

    fn row_of(&self, character: CharacterId) -> (u64, u16) {
        self.stored_rows()[&character]
    }

    fn stored_rows(&self) -> HashMap<CharacterId, (u64, u16)> {
        self.store.stored.lock().unwrap().rows.clone()
    }
}

/// D156: a joint save writes both characters in one transaction and answers each part.
#[test]
fn a_joint_save_writes_both_characters_at_once_and_answers_each_part() {
    let rt = runtime();
    let b = bench(&rt, true, FAST);
    b.worker.claim(HERO, OLD, 0);
    b.worker.claim(MATE, NEW, 0);
    b.worker.submit(job_of(HERO, OLD, 1, 5));
    b.worker
        .submit_joint([job_of(HERO, OLD, 2, 10), job_of(MATE, NEW, 1, 20)]);
    b.drain(&rt);
    assert_eq!((b.row_of(HERO), b.row_of(MATE)), ((2, 10), (1, 20)));
    assert_eq!(b.store.stored.lock().unwrap().joint, 1);
    let answers = b.answers_of();
    assert!(answers.contains(&(HERO, 2, SaveOutcome::Durable)), "{answers:?}");
    assert!(answers.contains(&(MATE, 1, SaveOutcome::Durable)), "{answers:?}");
}

/// D156: a joint save that failed every attempt is parked; a later snapshot of either character joins it, and the
/// barrier is written as a whole: neither side is ever stored alone.
#[test]
fn a_failed_joint_save_is_parked_and_a_later_snapshot_of_either_writes_it_whole() {
    let rt = runtime();
    let b = bench(&rt, true, FAST);
    b.store.fail_next(&[Fail::Passing; 4]);
    b.worker.claim(HERO, OLD, 0);
    b.worker.claim(MATE, NEW, 0);
    b.worker
        .submit_joint([job_of(HERO, OLD, 1, 10), job_of(MATE, NEW, 1, 20)]);
    b.wait_parked(&rt);
    assert_eq!(
        b.answers_of(),
        [(HERO, 1, SaveOutcome::Failed), (MATE, 1, SaveOutcome::Failed)]
    );
    assert_eq!((b.row_of(HERO), b.row_of(MATE)), ((0, 0), (0, 0)), "nothing stored");
    // The giver moves on: its next snapshot joins the parked barrier (its part replaced), both are written.
    b.worker.submit(job_of(HERO, OLD, 2, 11));
    b.drain(&rt);
    assert_eq!((b.row_of(HERO), b.row_of(MATE)), ((2, 11), (1, 20)));
    assert_eq!(b.store.stored.lock().unwrap().joint, 1);
    let answers = b.answers_of();
    assert!(
        answers.ends_with(&[(HERO, 2, SaveOutcome::Durable), (MATE, 1, SaveOutcome::Durable)])
            || answers.ends_with(&[(MATE, 1, SaveOutcome::Durable), (HERO, 2, SaveOutcome::Durable)]),
        "{answers:?}"
    );
}

/// D156: a save with realm rows writes them with the character and tells the realm; failed, the realm hears it and the
/// reservation stays, and the character's next snapshot writes both.
#[test]
fn a_save_with_realm_rows_tells_the_realm_and_a_failed_one_is_written_by_the_next_snapshot() {
    let rt = runtime();
    let (b, told) = realm_bench(&rt, FAST);
    let rows = RealmWrite::Relations(vec![persistence::RelationRow {
        character: HERO,
        related: MATE,
        relation: Some(1),
    }]);
    b.worker.claim(HERO, OLD, 0);
    b.store.fail_next(&[Fail::Passing; 4]);
    b.worker.submit_with(job(OLD, 1, 10), realm::RealmOpId(5), rows.clone());
    b.wait_parked(&rt);
    assert_eq!(
        *told.lock().unwrap(),
        [(realm::RealmOpId(5), realm::WriteResult::Failed)]
    );
    assert!(b.store.stored.lock().unwrap().realm.is_empty());
    b.worker.submit(job(OLD, 2, 11));
    b.drain(&rt);
    assert_eq!(
        *told.lock().unwrap(),
        [
            (realm::RealmOpId(5), realm::WriteResult::Failed),
            (realm::RealmOpId(5), realm::WriteResult::Stored)
        ]
    );
    assert_eq!(b.row_of(HERO), (2, 11));
    assert_eq!(b.store.stored.lock().unwrap().realm, [(HERO, rows)]);
}

/// A barrier of a session that does not hold its character is never written: its parts are answered taken over and
/// the realm hears the operation abandoned (it releases the reservation).
#[test]
fn a_barrier_of_a_session_that_does_not_hold_its_character_is_abandoned() {
    let rt = runtime();
    let (b, told) = realm_bench(&rt, FAST);
    b.worker.claim(HERO, NEW, 0);
    b.worker
        .submit_with(job(OLD, 1, 10), realm::RealmOpId(9), RealmWrite::None);
    b.drain(&rt);
    assert_eq!(b.answers(), [(1, SaveOutcome::TakenOver)]);
    assert_eq!(
        *told.lock().unwrap(),
        [(realm::RealmOpId(9), realm::WriteResult::Abandoned)]
    );
    assert_eq!(b.row_of(HERO), (0, 0));
}

/// Review R1-2: a parked barrier never blocks the ones queued behind it for good. A barrier queued behind it unparks
/// it (it is written again first, with its own parts), and so does a snapshot that joins a later barrier: once the
/// store is back, everything is written in order.
#[test]
fn a_parked_barrier_is_written_again_when_something_queues_behind_it() {
    let rt = runtime();
    let (b, told) = realm_bench(&rt, FAST);
    b.worker.claim(HERO, OLD, 0);
    b.worker.claim(MATE, NEW, 0);
    // The store is down for the joint save's attempts and for its retry when the save with rows queues behind it.
    b.store.fail_next(&[Fail::Passing; 8]);
    b.worker
        .submit_joint([job_of(HERO, OLD, 1, 10), job_of(MATE, NEW, 1, 20)]);
    b.wait_parked(&rt);
    b.worker
        .submit_with(job(OLD, 2, 11), realm::RealmOpId(3), RealmWrite::None);
    b.wait_parked(&rt);
    assert_eq!(
        b.store.attempts().len(),
        16,
        "the joint save was tried again, then parked again"
    );
    assert!(told.lock().unwrap().is_empty(), "the save with rows waits behind it");
    // The store is back: a later snapshot joins the last barrier and unparks the first one.
    b.worker.submit(job(OLD, 3, 12));
    b.drain(&rt);
    assert_eq!(b.store.stored.lock().unwrap().joint, 1);
    assert_eq!((b.row_of(HERO), b.row_of(MATE)), ((3, 12), (1, 20)));
    assert_eq!(
        *told.lock().unwrap(),
        [(realm::RealmOpId(3), realm::WriteResult::Stored)]
    );
}

/// Review R1-16: a joint save parked by an outage whose other character is deleted meanwhile can never be written: it
/// is dropped (both parts answered failed), and the surviving character's saves go on alone. A save with realm rows
/// of a character that is not stored tells the realm it is abandoned. A character still held, or with saves not
/// settled, is unsettled (its deletion waits).
#[test]
fn a_barrier_with_a_deleted_character_is_dropped_and_the_partner_goes_on() {
    let rt = runtime();
    let (b, told) = realm_bench(&rt, FAST);
    b.worker.claim(HERO, OLD, 0);
    b.worker.claim(MATE, NEW, 0);
    b.store.fail_next(&[Fail::Passing; 4]);
    b.worker
        .submit_joint([job_of(HERO, OLD, 1, 10), job_of(MATE, NEW, 1, 20)]);
    b.wait_parked(&rt);
    b.worker.release(MATE, NEW);
    assert!(b.worker.is_unsettled(MATE), "its joint save is parked");
    // The mate is deleted while the barrier is parked.
    b.store.stored.lock().unwrap().rows.remove(&MATE);
    b.worker.submit(job_of(HERO, OLD, 2, 11));
    b.drain(&rt);
    let answers = b.answers_of();
    assert!(
        answers.ends_with(&[(HERO, 2, SaveOutcome::Failed), (MATE, 1, SaveOutcome::Failed)]),
        "{answers:?}"
    );
    assert!(!b.worker.is_unsettled(MATE));
    // The hero's next save is written alone.
    b.worker.submit(job_of(HERO, OLD, 3, 12));
    b.drain(&rt);
    assert_eq!(b.row_of(HERO), (3, 12));
    assert!(b.worker.is_unsettled(HERO), "still held in the world");
    // A save with realm rows of a character that is not stored: abandoned.
    let ghost = CharacterId::new(99);
    b.worker.claim(ghost, THIRD, 0);
    b.worker
        .submit_with(job_of(ghost, THIRD, 1, 1), realm::RealmOpId(4), RealmWrite::None);
    b.drain(&rt);
    assert_eq!(
        *told.lock().unwrap(),
        [(realm::RealmOpId(4), realm::WriteResult::Abandoned)]
    );
}

/// Review R1-7: a save with realm rows tells the realm before it answers the shard, so the realm's `WriteDone` is
/// queued before the shard releases what the save held (`rc_reg 1`): a page the client asks for then finds the row.
#[test]
fn a_save_with_realm_rows_tells_the_realm_before_the_shard() {
    let rt = runtime();
    let store = FakeStore::new(true);
    let told = Arc::new(Mutex::new(Vec::new()));
    let seen = Arc::new(Mutex::new(Vec::new()));
    let (told_by_answer, seen_by_answer) = (Arc::clone(&told), Arc::clone(&seen));
    let realm_sink = Arc::clone(&told);
    let worker = SaveWorker::new(
        Arc::clone(&store) as Arc<dyn CharacterRepository>,
        FAST,
        rt.handle().clone(),
        Arc::new(move |answer: SaveAnswer| {
            // What the realm had heard when the shard was answered.
            let heard: usize = told_by_answer.lock().unwrap().len();
            seen_by_answer.lock().unwrap().push((answer.version, heard));
        }),
    )
    .with_realm(Arc::new(move |op, result| {
        realm_sink.lock().unwrap().push((op, result));
    }));
    worker.claim(HERO, OLD, 0);
    worker.submit_with(job(OLD, 1, 10), realm::RealmOpId(5), RealmWrite::None);
    rt.block_on(worker.drained(tokio::time::Instant::now() + Duration::from_secs(5)));
    assert_eq!(
        *told.lock().unwrap(),
        [(realm::RealmOpId(5), realm::WriteResult::Stored)]
    );
    assert_eq!(*seen.lock().unwrap(), [(1, 1)], "the realm heard first");
}

/// Review R1-11: an item in a save's realm rows (a listing's, a parcel's, the family warehouse's) is in no snapshot
/// while the save is not written; the content's removal check counts it until it is.
#[test]
fn items_in_realm_rows_not_written_yet_count_as_pending() {
    use ids::{ItemInstanceId, ItemVnum};
    let rt = runtime();
    let (b, _) = realm_bench(&rt, FAST);
    let listed = ItemVnum::new(4321);
    let row = persistence::ListingRow {
        id: 100,
        seller: HERO,
        item_id: ItemInstanceId::new(55),
        item: persistence::ItemValues::new(listed, 3),
        amount: 3,
        sold: 0,
        price: 10,
        package: false,
        medal: false,
        days: 1,
        listed_at: Timestamp::from_unix_micros(0),
        expires_at: Timestamp::from_unix_micros(1),
        gold_held: 0,
        sale_fee_percent: 5,
        version: 1,
    };
    b.worker.claim(HERO, OLD, 0);
    b.store.fail_next(&[Fail::Passing; 4]);
    b.worker.submit_with(
        job(OLD, 1, 10),
        realm::RealmOpId(5),
        RealmWrite::BazaarList(Box::new(row)),
    );
    b.wait_parked(&rt);
    assert_eq!(
        b.worker.items_pending(&[listed]),
        1,
        "the listed item counts while its save waits"
    );
    assert_eq!(b.worker.items_pending(&[ItemVnum::new(1)]), 0);
    b.worker.submit(job(OLD, 2, 11));
    b.drain(&rt);
    assert_eq!(b.worker.items_pending(&[listed]), 0, "stored: the store counts it now");
}
