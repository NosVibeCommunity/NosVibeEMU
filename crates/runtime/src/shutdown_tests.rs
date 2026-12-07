//! The stop's recordings phase (`docs/spec/toolkit/recorder.md` §5): a recording running when the world stops is
//! written before [`Runtime::shutdown`] returns, even when the world's deadline passed before its shard reached its
//! end; one that cannot be written in the recordings' budget is reported lost.

use crate::config::{ClockMode, RuntimeConfig};
use crate::host::ShardHost;
use crate::runtime::{RECORDING_BUDGET, Runtime};
use ids::ChannelId;
use shard::Recording;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::time::Instant;

/// A writer that takes a second, then writes.
fn slow(dir: &Path, recording: &Recording) -> io::Result<PathBuf> {
    std::thread::sleep(Duration::from_secs(1));
    crate::record::write(dir, recording)
}

/// A writer that takes two seconds, then fails.
fn stuck(_: &Path, _: &Recording) -> io::Result<PathBuf> {
    std::thread::sleep(Duration::from_secs(2));
    Err(io::Error::other("the disk is gone"))
}

/// A world of one shard on the synthetic content, its recordings in `dir` written by `writer`, recording.
fn recording_world(tokio: &tokio::runtime::Runtime, dir: &Path, writer: crate::record::Writer) -> Runtime {
    let content = content::load(&Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content")).unwrap();
    let registry = game_api::RegistryBuilder::new().build().unwrap();
    let mut config = RuntimeConfig::new(vec![ChannelId::new(1)]);
    config.clock = ClockMode::Manual;
    config.recordings = dir.to_path_buf();
    let world = tokio
        .block_on(Runtime::start_with_writer(
            &config,
            Arc::new(content),
            Arc::new(registry),
            &persistence::MemoryStore::repositories(),
            tokio.handle().clone(),
            writer,
        ))
        .unwrap();
    let started = tokio
        .block_on(world.shared.hub.ask(0, ShardHost::start_recording))
        .unwrap();
    assert_eq!(started["recording"], serde_json::json!(true), "{started}");
    world
}

fn scratch(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("nosvibe-shutdown-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    dir
}

fn tokio() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_multi_thread()
        .worker_threads(1)
        .enable_all()
        .build()
        .unwrap()
}

/// The world's deadline is already over when the stop starts, so the shard has not even taken the stop yet: its
/// running recording is written all the same, before the stop returns, and the stop says nothing was lost.
#[test]
fn a_recording_running_at_the_stop_is_written_before_it_returns() {
    let tokio = tokio();
    let dir = scratch("written");
    let world = recording_world(&tokio, &dir, slow);
    let started = std::time::Instant::now();
    let stopped = tokio.block_on(world.shutdown_within(Instant::now(), RECORDING_BUDGET));
    let files = std::fs::read_dir(&dir).map(Iterator::count).unwrap_or(0);
    let _ = std::fs::remove_dir_all(&dir);
    assert_eq!(stopped.recordings_unfinished, 0, "{stopped:?}");
    assert_eq!(stopped.threads_stuck, 0, "{stopped:?}");
    assert_eq!(files, 1, "the recording is on the disk when the stop returns");
    assert!(started.elapsed() >= Duration::from_secs(1), "it waited for the write");
}

/// A write that outlasts the recordings' budget: the stop ends at the budget and reports the recording lost.
#[test]
fn a_recording_not_written_within_the_budget_is_reported() {
    let tokio = tokio();
    let dir = scratch("lost");
    let world = recording_world(&tokio, &dir, stuck);
    let started = std::time::Instant::now();
    let stopped = tokio.block_on(world.shutdown_within(Instant::now(), Duration::from_millis(300)));
    let took = started.elapsed();
    assert_eq!(stopped.recordings_unfinished, 1, "{stopped:?}");
    assert!(took < Duration::from_secs(2), "the stop ended at the budget: {took:?}");
    // Once the write failed, the recording is lost, not pending.
    std::thread::sleep(Duration::from_secs(3));
    let _ = std::fs::remove_dir_all(&dir);
}

/// A realm store whose writes take `delay` each, then are counted.
struct SlowRealm {
    delay: Duration,
    written: std::sync::atomic::AtomicUsize,
}

impl persistence::RealmRepository for SlowRealm {
    fn apply_realm(&self, _: persistence::RealmWrite) -> persistence::RepoFuture<'_, ()> {
        Box::pin(async move {
            tokio::time::sleep(self.delay).await;
            self.written.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        })
    }

    fn relations(&self, _: ids::CharacterId) -> persistence::RepoFuture<'_, Vec<persistence::RelationRow>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn named_relations(&self, _: ids::CharacterId) -> persistence::RepoFuture<'_, Vec<persistence::NamedRelation>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn send_note(
        &self,
        _: persistence::NewNote,
        _: persistence::NoteLimits,
    ) -> persistence::RepoFuture<'_, persistence::StoredNote, persistence::SendNoteError> {
        Box::pin(async { Err(persistence::SendNoteError::NotFound) })
    }

    fn notes(&self, _: ids::CharacterId) -> persistence::RepoFuture<'_, Vec<persistence::StoredNote>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn open_note(
        &self,
        _: ids::CharacterId,
        _: persistence::NoteBox,
        _: u64,
    ) -> persistence::RepoFuture<'_, Option<persistence::StoredNote>> {
        Box::pin(async { Ok(None) })
    }

    fn delete_note(&self, _: ids::CharacterId, _: persistence::NoteBox, _: u64) -> persistence::RepoFuture<'_, bool> {
        Box::pin(async { Ok(false) })
    }

    fn character_by_name<'a>(&'a self, _: &'a str) -> persistence::RepoFuture<'a, Option<(ids::CharacterId, String)>> {
        Box::pin(async { Ok(None) })
    }

    fn parcels(&self, _: ids::CharacterId) -> persistence::RepoFuture<'_, Vec<persistence::StoredParcel>> {
        Box::pin(async { Ok(Vec::new()) })
    }

    fn families(&self) -> persistence::RepoFuture<'_, persistence::LoadedFamilyRows> {
        Box::pin(async { Ok(persistence::LoadedFamilyRows::default()) })
    }
    fn load_bazaar_listings(&self) -> persistence::RepoFuture<'_, Vec<persistence::LoadedListing>> {
        Box::pin(async { Ok(Vec::new()) })
    }
}

/// Queues `rows` realm writes on a write-behind over `store`, then lets go of the queue, as the realm's thread does at
/// its end.
fn queued(tokio: &tokio::runtime::Runtime, store: &Arc<SlowRealm>, rows: usize) -> crate::realm_host::WriteBehind {
    let loaded: crate::realm_host::Loaded = Arc::new(|_| {});
    let (queue, writes) = crate::realm_host::spawn_write_behind(
        Arc::clone(store) as Arc<dyn persistence::RealmRepository>,
        loaded,
        tokio.handle(),
    );
    for _ in 0..rows {
        queue.send(crate::realm_host::Behind::Write(realm::RealmWrite::None));
    }
    drop(queue);
    writes
}

/// Review R1-7: the stop waits for the realm's queued rows (relations) before the store closes, until its deadline;
/// what is still queued then is reported.
#[test]
fn the_stop_waits_for_the_realms_queued_rows_until_its_deadline() {
    let tokio = tokio();
    let store = Arc::new(SlowRealm {
        delay: Duration::from_millis(30),
        written: std::sync::atomic::AtomicUsize::new(0),
    });
    let writes = queued(&tokio, &store, 3);
    let left = tokio.block_on(writes.drained(Instant::now() + Duration::from_secs(10)));
    assert_eq!(left, 0);
    assert_eq!(
        store.written.load(std::sync::atomic::Ordering::SeqCst),
        3,
        "every row written"
    );

    let stuck = Arc::new(SlowRealm {
        delay: Duration::from_secs(5),
        written: std::sync::atomic::AtomicUsize::new(0),
    });
    let writes = queued(&tokio, &stuck, 2);
    let left = tokio.block_on(writes.drained(Instant::now() + Duration::from_millis(10)));
    assert_eq!(left, 2, "both still queued at the deadline");
}
