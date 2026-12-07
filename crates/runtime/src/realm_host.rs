//! The realm's host (D153, `docs/spec/realm/coordinator.md` §7): the realm coordinator on a thread of its own
//! (`realm-0`) with a bounded inbox, the routing of its answers into the shards' inboxes, and its write-behind worker
//! for the realm's own rows (relations, notes; later family logs) and its reads (relations, notes and parcels).
//!
//! - A shard's request takes a place in the inbox; when the inbox is full it is refused and its requester answered
//!   "busy" (`realm::RealmRequest::refused`): a broadcast is dropped and logged. A presence report is never refused
//!   (the directory would go stale), nor is the save worker's `WriteDone`.
//! - The realm's faults are contained inside [`realm::Realm::handle`]; the host logs them.
//! - Its write-behind queue is bounded ([`WRITE_BEHIND_LIMIT`], plan §6): when it is full the realm's thread waits for
//!   a place (the rows are never dropped for room). The task ends once the realm's thread ended and every row queued
//!   before is written; the runtime's stop waits for it until its deadline ([`WriteBehind`]), so the store does not
//!   close under queued relation writes (review R1-7).

use crate::clock::Clock;
use crate::convert;
use crate::host::Envelope;
use crate::hub::Hub;
use crate::runtime::RuntimeError;
use persistence::RealmRepository;
use realm::{
    Realm, RealmInbound, RealmOpId, RealmOutbound, RealmRecording, RealmRequest, RealmStats, RealmWrite, Refusal,
    ShardIndex, Tick, WriteResult,
};
use shard::Inbound;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use std::time::Duration;
use tokio::sync::oneshot;

/// A message to the realm's thread.
#[derive(Debug)]
pub(crate) enum RealmEnvelope {
    /// A message for the realm; `admitted` when it took a place in the inbox.
    Message { message: RealmInbound, admitted: bool },
    /// Start (or stop and hand over) the realm's recording.
    Record {
        /// Start when `true`; stop when `false`.
        start: bool,
        /// The stopped recording.
        reply: oneshot::Sender<Option<RealmRecording>>,
    },
    /// A view of the realm, for `realm.status`.
    Inspect(oneshot::Sender<RealmView>),
    /// Whether a character is the head of a family (the character screen refuses to delete it: R1-2).
    FamilyHead {
        /// The character.
        character: ids::CharacterId,
        /// The answer.
        reply: oneshot::Sender<bool>,
    },
    /// Whether a character has bazaar listings, stored or being listed (the character screen refuses to delete it:
    /// review R1-5).
    HasBazaarListings {
        /// The character.
        character: ids::CharacterId,
        /// The answer.
        reply: oneshot::Sender<bool>,
    },
    /// A content version was committed that changes what the bazaar's search keys come from: the realm's thread
    /// computes the listings' keys from it and gives the realm those that changed (review R1-10).
    Reindex(Arc<content::Content>),
    /// The runtime stops: end the thread.
    Halt,
}

/// What `realm.status` shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RealmView {
    /// Characters in the directory.
    pub(crate) online: usize,
    /// Operations reserved.
    pub(crate) reservations: usize,
    /// Operations made final.
    pub(crate) finalized: u64,
    /// Its counters.
    pub(crate) stats: RealmStats,
    /// Whether a recording runs.
    pub(crate) recording: bool,
}

/// The realm's thread, as the shards and the save worker reach it.
#[derive(Debug)]
pub(crate) struct RealmLink {
    inbox: Mutex<Option<Sender<RealmEnvelope>>>,
    admitted: AtomicUsize,
    limit: usize,
    /// Requests refused because the inbox was full.
    refused: AtomicUsize,
}

impl RealmLink {
    pub(crate) fn new(inbox: Sender<RealmEnvelope>, limit: usize) -> Self {
        Self {
            inbox: Mutex::new(Some(inbox)),
            admitted: AtomicUsize::new(0),
            limit: limit.max(1),
            refused: AtomicUsize::new(0),
        }
    }

    fn send(&self, envelope: RealmEnvelope) -> Result<(), RealmEnvelope> {
        // Nothing panics while holding the lock.
        match &*self.inbox.lock().unwrap_or_else(PoisonError::into_inner) {
            Some(inbox) => inbox.send(envelope).map_err(|error| error.0),
            None => Err(envelope),
        }
    }

    /// A shard's request: in the inbox, or refused when it is full (a presence report never is); the refused request
    /// comes back.
    ///
    /// # Errors
    /// The request, refused.
    pub(crate) fn request(&self, shard: ShardIndex, request: RealmRequest) -> Result<(), RealmRequest> {
        let admitted = !request.is_never_refused();
        if admitted
            && self
                .admitted
                .try_update(Ordering::AcqRel, Ordering::Acquire, |n| {
                    (n < self.limit).then_some(n + 1)
                })
                .is_err()
        {
            self.refused.fetch_add(1, Ordering::Relaxed);
            return Err(request);
        }
        let message = RealmInbound::Request { shard, request };
        self.send(RealmEnvelope::Message { message, admitted })
            .map_err(|envelope| {
                if admitted {
                    self.release_place();
                }
                match envelope {
                    RealmEnvelope::Message {
                        message: RealmInbound::Request { request, .. },
                        ..
                    } => request,
                    _ => unreachable!("the envelope sent"),
                }
            })
    }

    /// The save worker's answer to a save with realm rows: never refused.
    pub(crate) fn write_done(&self, op: RealmOpId, result: WriteResult) {
        let message = RealmInbound::WriteDone { op, result };
        if self
            .send(RealmEnvelope::Message {
                message,
                admitted: false,
            })
            .is_err()
        {
            tracing::warn!(%op, ?result, "the realm is gone: a write's answer was dropped");
        }
    }

    /// The write-behind's answer (a character's relations, a mail job's outcome): never refused.
    pub(crate) fn behind(&self, message: RealmInbound) {
        if self
            .send(RealmEnvelope::Message {
                message,
                admitted: false,
            })
            .is_err()
        {
            tracing::debug!("the realm is gone: a write-behind answer was dropped");
        }
    }

    /// A character was deleted on the character screen at `at` (microseconds since the Unix epoch): never refused.
    pub(crate) fn character_deleted(&self, character: ids::CharacterId, at: i64) {
        let message = RealmInbound::CharacterDeleted { character, at };
        if self
            .send(RealmEnvelope::Message {
                message,
                admitted: false,
            })
            .is_err()
        {
            tracing::debug!(%character, "the realm is gone: a deletion notice was dropped");
        }
    }

    fn release_place(&self) {
        let _ = self
            .admitted
            .try_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_sub(1));
    }

    /// Starts or stops the realm's recording; the stopped recording.
    pub(crate) async fn record(&self, start: bool) -> Option<RealmRecording> {
        let (reply, answer) = oneshot::channel();
        self.send(RealmEnvelope::Record { start, reply }).ok()?;
        answer.await.ok().flatten()
    }

    /// Whether `character` heads a family; `None` when the realm is gone.
    pub(crate) async fn is_family_head(&self, character: ids::CharacterId) -> Option<bool> {
        let (reply, answer) = oneshot::channel();
        self.send(RealmEnvelope::FamilyHead { character, reply }).ok()?;
        answer.await.ok()
    }

    /// Recomputes the bazaar's search keys from `content` (a committed version), after what the realm was sent before.
    pub(crate) fn reindex_bazaar(&self, content: Arc<content::Content>) {
        if self.send(RealmEnvelope::Reindex(content)).is_err() {
            tracing::debug!("the realm is gone: the bazaar is not reindexed");
        }
    }

    /// Whether `character` has bazaar listings, stored or being listed; `None` when the realm is gone.
    pub(crate) async fn has_bazaar_listings(&self, character: ids::CharacterId) -> Option<bool> {
        let (reply, answer) = oneshot::channel();
        self.send(RealmEnvelope::HasBazaarListings { character, reply }).ok()?;
        answer.await.ok()
    }

    /// A view of the realm; `None` when it is gone.
    pub(crate) async fn inspect(&self) -> Option<RealmView> {
        let (reply, answer) = oneshot::channel();
        self.send(RealmEnvelope::Inspect(reply)).ok()?;
        answer.await.ok()
    }

    /// Ends the realm's thread (after the shards stopped and the saves were written).
    pub(crate) fn halt(&self) {
        let _ = self.send(RealmEnvelope::Halt);
    }

    /// How many requests were refused because the inbox was full.
    pub(crate) fn refused(&self) -> usize {
        self.refused.load(Ordering::Relaxed)
    }
}

/// The most rows and loads the realm's write-behind queue holds; beyond, the realm's thread waits for a place.
pub(crate) const WRITE_BEHIND_LIMIT: usize = 4096;

/// The realm's write-behind task, as the runtime's stop waits for it.
#[derive(Debug)]
pub(crate) struct WriteBehind {
    task: tokio::task::JoinHandle<()>,
    /// Rows and loads queued and not done yet.
    pending: Arc<AtomicUsize>,
}

impl WriteBehind {
    /// Waits until every queued row is written (the task ends once the realm's thread dropped its end of the queue),
    /// at most until `deadline`; how many were left unfinished (0 when it drained).
    pub(crate) async fn drained(self, deadline: tokio::time::Instant) -> usize {
        // A deadline already gone still gives the queue a moment: the realm's thread just ended.
        let until = deadline.max(tokio::time::Instant::now() + Duration::from_millis(100));
        match tokio::time::timeout_at(until, self.task).await {
            Ok(_) => 0,
            Err(_) => self.pending.load(Ordering::Acquire).max(1),
        }
    }
}

/// Starts the realm's thread (`realm-0`) with `families` and the bazaar's `listings` as stored ([`load_families`],
/// [`load_listings`], read before: D163, D167) and its write-behind worker on `tokio`.
///
/// # Errors
/// [`RuntimeError::Spawn`] when the thread cannot be started.
pub(crate) fn start(
    inbox: Receiver<RealmEnvelope>,
    hub: Arc<Hub>,
    clock: Arc<Clock>,
    repository: Arc<dyn RealmRepository>,
    families: realm::family_msg::LoadedFamilies,
    listings: Vec<realm::Listing>,
    tokio: &tokio::runtime::Handle,
) -> Result<(JoinHandle<()>, WriteBehind), RuntimeError> {
    let to_realm = Arc::clone(&hub);
    let loaded: Loaded = Arc::new(move |message| to_realm.realm.behind(message));
    let (queue, writes) = spawn_write_behind(repository, loaded, tokio);
    let thread = std::thread::Builder::new()
        .name("realm-0".to_owned())
        .spawn(move || {
            let mut realm = Realm::with_listings(listings);
            realm.load_families(families);
            run(realm, &inbox, &hub, &clock, &queue);
        })
        .map_err(RuntimeError::Spawn)?;
    Ok((thread, writes))
}

/// Where the write-behind's answers go (a character's relations, a mail job's outcome): the realm's inbox.
pub(crate) type Loaded = Arc<dyn Fn(RealmInbound) + Send + Sync>;

/// Starts the write-behind task on `tokio`: the realm thread's end of its queue, and the task as the stop waits for it.
pub(crate) fn spawn_write_behind(
    repository: Arc<dyn RealmRepository>,
    loaded: Loaded,
    tokio: &tokio::runtime::Handle,
) -> (Queue, WriteBehind) {
    let (sender, rows) = tokio::sync::mpsc::channel(WRITE_BEHIND_LIMIT);
    let pending = Arc::new(AtomicUsize::new(0));
    let task = tokio.spawn(write_behind(rows, repository, loaded, Arc::clone(&pending)));
    (
        Queue {
            sender,
            pending: Arc::clone(&pending),
        },
        WriteBehind { task, pending },
    )
}

/// The realm thread's end of the write-behind queue.
pub(crate) struct Queue {
    sender: tokio::sync::mpsc::Sender<Behind>,
    pending: Arc<AtomicUsize>,
}

impl Queue {
    /// Queues a row or a load, waiting for a place when the queue is full (never dropped for room). Not from inside
    /// the network runtime (the realm's thread is a thread of its own).
    pub(crate) fn send(&self, behind: Behind) {
        self.pending.fetch_add(1, Ordering::AcqRel);
        if self.sender.blocking_send(behind).is_err() {
            self.pending.fetch_sub(1, Ordering::AcqRel);
            tracing::error!("the realm's write-behind is gone: a realm row was dropped");
        }
    }
}

/// The families as stored, read again a few times when the store fails.
///
/// # Errors
/// [`RuntimeError::Families`] when the last attempt fails: the world does not start (R1-19).
pub(crate) async fn load_families(
    repository: &dyn RealmRepository,
) -> Result<realm::family_msg::LoadedFamilies, RuntimeError> {
    const ATTEMPTS: u32 = 5;
    let mut attempt = 1;
    loop {
        match repository.families().await {
            Ok(rows) => {
                tracing::info!(families = rows.families.len(), "families loaded");
                return Ok(crate::family_convert::loaded_families(&rows));
            }
            Err(error) if attempt == ATTEMPTS => {
                tracing::error!(%error, "reading the families failed: the world does not start");
                return Err(RuntimeError::Families(error.to_string()));
            }
            Err(error) => {
                tracing::warn!(%error, attempt, "reading the families failed; retrying");
                tokio::time::sleep(Duration::from_millis(100 << attempt)).await;
                attempt += 1;
            }
        }
    }
}

/// Every stored bazaar listing as the realm keeps it (D167: the realm decides on nothing older), its search keys from
/// `content`, read again a few times when the store fails.
///
/// # Errors
/// [`RuntimeError::Bazaar`] when the last attempt fails: the world does not start (a bazaar started empty would show
/// none of the stored listings, and their sellers could not claim them; task 8.8 Q9).
pub(crate) async fn load_listings(
    repository: &dyn RealmRepository,
    content: &content::Content,
) -> Result<Vec<realm::Listing>, RuntimeError> {
    const ATTEMPTS: u32 = 5;
    let mut attempt = 1;
    loop {
        match repository.load_bazaar_listings().await {
            Ok(rows) => {
                tracing::info!(listings = rows.len(), "bazaar listings loaded");
                return Ok(rows.iter().map(|row| convert::realm_listing(row, content)).collect());
            }
            Err(error) if attempt == ATTEMPTS => {
                tracing::error!(%error, "reading the bazaar listings failed: the world does not start");
                return Err(RuntimeError::Bazaar(error.to_string()));
            }
            Err(error) => {
                tracing::warn!(%error, attempt, "reading the bazaar listings failed; retrying");
                tokio::time::sleep(Duration::from_millis(100 << attempt)).await;
                attempt += 1;
            }
        }
    }
}

/// Whether a content change touches what the bazaar's search keys come from: the item definitions (kind, type,
/// level, class) and attributes, or `bazaar.toml`'s tree (review R1-10).
#[must_use]
pub fn bazaar_keys_touched(diff: &content::Diff) -> bool {
    use content::reload::ContentPart;
    [
        ContentPart::ItemStats,
        ContentPart::ItemAttributes,
        ContentPart::BazaarRules,
    ]
    .into_iter()
    .any(|part| diff.changed(part))
}

/// The search keys `content` gives the realm's listings, those that differ from the keys they have: every stored
/// listing, and every listing reserved and not stored yet, by number (review R1-10). An item text that does not read
/// keeps its keys.
#[must_use]
pub fn bazaar_reindex(realm: &Realm, content: &content::Content) -> Box<[(u64, realm::SearchKeys)]> {
    let reserved = realm
        .reservations()
        .iter()
        .filter_map(|(_, reservation)| match &reservation.op {
            realm::RealmOp::Bazaar(op) if op.kind == realm::BazaarOpKind::List => op.item.as_deref(),
            _ => None,
        });
    realm
        .bazaar()
        .iter()
        .chain(reserved)
        .filter_map(|listing| {
            let item = world::items::item_of_text(&listing.item)?;
            let keys = convert::listing_keys(&item, content);
            (keys != listing.keys).then_some((listing.id, keys))
        })
        .collect()
}

/// Monotonicity gate for bazaar reindexing: accepts a newer or repeated version (so a late shard finishing the same
/// reload still reindexes its late listings), and ignores an older version queued behind a newer reload.
pub(crate) fn accept_reindex(latest: &mut Option<content::ContentVersion>, version: content::ContentVersion) -> bool {
    if latest.is_some_and(|seen| version < seen) {
        return false;
    }
    *latest = Some(version);
    true
}

/// Whether `character` has bazaar listings: stored ones (for sale, sold out or expired, until claimed) or one reserved
/// and not stored yet (review R1-5).
pub(crate) fn has_bazaar_listings(realm: &Realm, character: ids::CharacterId) -> bool {
    realm.bazaar().count_of(character) > 0
        || realm.reservations().iter().any(|(_, reservation)| {
            matches!(&reservation.op, realm::RealmOp::Bazaar(op)
                if op.kind == realm::BazaarOpKind::List && op.character == character)
        })
}

fn run(mut realm: Realm, inbox: &Receiver<RealmEnvelope>, hub: &Hub, clock: &Clock, persist: &Queue) {
    let mut reindexed_version: Option<content::ContentVersion> = None;
    while let Ok(envelope) = inbox.recv() {
        match envelope {
            RealmEnvelope::Message { message, admitted } => {
                if admitted {
                    hub.realm.release_place();
                }
                step(&mut realm, message, hub, clock, persist);
            }
            RealmEnvelope::Reindex(content) => {
                if !accept_reindex(&mut reindexed_version, content.version()) {
                    continue;
                }
                let keys = bazaar_reindex(&realm, &content);
                if !keys.is_empty() {
                    tracing::info!(listings = keys.len(), version = %content.version(), "bazaar listings reindexed");
                    step(&mut realm, RealmInbound::ReindexBazaar { keys }, hub, clock, persist);
                }
            }
            RealmEnvelope::Record { start, reply } => {
                let stopped = if start {
                    realm.start_recording();
                    None
                } else {
                    realm.stop_recording()
                };
                let _ = reply.send(stopped);
            }
            RealmEnvelope::FamilyHead { character, reply } => {
                let _ = reply.send(realm.families().is_head(character));
            }
            RealmEnvelope::HasBazaarListings { character, reply } => {
                let _ = reply.send(has_bazaar_listings(&realm, character));
            }
            RealmEnvelope::Inspect(reply) => {
                let _ = reply.send(RealmView {
                    online: realm.directory().len(),
                    reservations: realm.reservations().len(),
                    finalized: realm.reservations().finalized(),
                    stats: realm.stats(),
                    recording: realm.is_recording(),
                });
            }
            RealmEnvelope::Halt => break,
        }
    }
    tracing::info!(stats = ?realm.stats(), "realm stopped");
}

/// Handles one message and does what the realm asks next, in order.
fn step(realm: &mut Realm, message: RealmInbound, hub: &Hub, clock: &Clock, persist: &Queue) {
    let now = Tick(clock.now().as_millis());
    for out in realm.handle(message, now) {
        match out {
            RealmOutbound::ToShard { shard, answer } => {
                let reserved = match &answer {
                    realm::RealmAnswer::Reserved { op_id, .. } => Some(*op_id),
                    _ => None,
                };
                if hub
                    .send(usize::from(shard), Envelope::Message(Inbound::Realm(answer)))
                    .is_err()
                {
                    tracing::debug!(shard, "a realm answer for a shard that is gone was dropped");
                    // Nobody saves the operation: its reservation is released (D156).
                    if let Some(op_id) = reserved {
                        hub.realm.write_done(op_id, WriteResult::Abandoned);
                    }
                }
            }
            RealmOutbound::Persist(write) => persist.send(Behind::Write(write)),
            RealmOutbound::Load(character) => persist.send(Behind::Load(character)),
            RealmOutbound::Mail(job) => persist.send(Behind::Mail(job)),
            RealmOutbound::Fault(fault) => {
                tracing::error!(during = fault.during, message = %fault.message,
                    released = ?fault.released, "the realm contained a fault");
            }
        }
    }
}

/// What the realm's write-behind does, in the order the realm asked.
#[derive(Debug)]
pub(crate) enum Behind {
    /// Write rows.
    Write(RealmWrite),
    /// Read a character's relations (after the writes before it) and give them to the realm.
    Load(ids::CharacterId),
    /// Run a mail job (after the writes before it) and give its outcome to the realm.
    Mail(realm::MailJob),
}

/// The realm's write-behind (non-economic rows): each write in order, retried a few times; each load in the same
/// order, so it reads every write the realm made before it (D162).
async fn write_behind(
    mut rows: tokio::sync::mpsc::Receiver<Behind>,
    repository: Arc<dyn RealmRepository>,
    loaded: Loaded,
    pending: Arc<AtomicUsize>,
) {
    while let Some(next) = rows.recv().await {
        match next {
            Behind::Write(write) => {
                // A disbanding stored frees its name for a founding (a dropped one keeps it held).
                if store(&*repository, &write).await
                    && let Some(family) = write.disbands()
                {
                    loaded(RealmInbound::FamilyDisbanded { family });
                }
            }
            Behind::Load(character) => {
                let message = match load(&*repository, character).await {
                    Some(relations) => RealmInbound::Loaded { character, relations },
                    None => RealmInbound::LoadFailed { character },
                };
                loaded(message);
            }
            Behind::Mail(job) => loaded(RealmInbound::Mail(crate::mail::run(&*repository, job).await)),
        }
        pending.fetch_sub(1, Ordering::AcqRel);
    }
}

/// Writes one realm write, retried a few times, then logged and dropped. Whether it was stored.
async fn store(repository: &dyn RealmRepository, write: &RealmWrite) -> bool {
    const ATTEMPTS: u32 = 5;
    let stored = convert::realm_write(write);
    for attempt in 1..=ATTEMPTS {
        match repository.apply_realm(stored.clone()).await {
            Ok(()) => return true,
            Err(error) if attempt == ATTEMPTS => {
                tracing::error!(%error, write = write.name(), "a realm write failed: dropped");
            }
            Err(error) => {
                tracing::warn!(%error, attempt, write = write.name(), "a realm write failed; retrying");
                tokio::time::sleep(Duration::from_millis(100 << attempt)).await;
            }
        }
    }
    false
}

/// A character's relations as stored, for the realm; read again a few times when the store fails, then `None`
/// (fail-closed: the character stays unloaded so a later entry retries rather than erasing saved blocks).
async fn load(repository: &dyn RealmRepository, character: ids::CharacterId) -> Option<Box<[realm::LoadedRelation]>> {
    const ATTEMPTS: u32 = 5;
    for attempt in 1..=ATTEMPTS {
        match repository.named_relations(character).await {
            Ok(rows) => {
                return Some(
                    rows.into_iter()
                        .filter_map(|row| {
                            Some(realm::LoadedRelation {
                                related: row.related,
                                relation: realm::RelationType::from_code(row.relation)?,
                                name: row.name.into_boxed_str(),
                            })
                        })
                        .collect(),
                );
            }
            Err(error) if attempt == ATTEMPTS => {
                tracing::error!(%error, %character, "reading a character's relations failed: staying unloaded");
            }
            Err(error) => {
                tracing::warn!(%error, attempt, %character, "reading a character's relations failed; retrying");
                tokio::time::sleep(std::time::Duration::from_millis(100 << attempt)).await;
            }
        }
    }
    None
}

/// The answer a shard gets for a request the realm's inbox refused.
pub(crate) fn busy(request: &RealmRequest) -> Option<realm::RealmAnswer> {
    request.refused(Refusal::Busy)
}

#[cfg(test)]
mod tests {
    use super::{has_bazaar_listings, load_families, load_listings};
    use crate::runtime::RuntimeError;
    use ids::CharacterId;
    use persistence::{
        LoadedFamilyRows, LoadedListing, NamedRelation, NewNote, NoteBox, NoteLimits, RealmRepository, RealmWrite,
        RelationRow, RepoError, RepoFuture, SendNoteError, StoredNote, StoredParcel,
    };

    /// A store whose families and bazaar listings cannot be read; nothing else is asked of it.
    struct Unreadable;

    fn never<T>() -> T {
        unreachable!("only the families and the listings are read")
    }

    impl RealmRepository for Unreadable {
        fn apply_realm(&self, _: RealmWrite) -> RepoFuture<'_, ()> {
            never()
        }
        fn relations(&self, _: CharacterId) -> RepoFuture<'_, Vec<RelationRow>> {
            never()
        }
        fn named_relations(&self, _: CharacterId) -> RepoFuture<'_, Vec<NamedRelation>> {
            never()
        }
        fn send_note(&self, _: NewNote, _: NoteLimits) -> RepoFuture<'_, StoredNote, SendNoteError> {
            never()
        }
        fn notes(&self, _: CharacterId) -> RepoFuture<'_, Vec<StoredNote>> {
            never()
        }
        fn open_note(&self, _: CharacterId, _: NoteBox, _: u64) -> RepoFuture<'_, Option<StoredNote>> {
            never()
        }
        fn delete_note(&self, _: CharacterId, _: NoteBox, _: u64) -> RepoFuture<'_, bool> {
            never()
        }
        fn character_by_name<'a>(&'a self, _: &'a str) -> RepoFuture<'a, Option<(CharacterId, String)>> {
            never()
        }
        fn parcels(&self, _: CharacterId) -> RepoFuture<'_, Vec<StoredParcel>> {
            never()
        }
        fn families(&self) -> RepoFuture<'_, LoadedFamilyRows> {
            Box::pin(async {
                Err(RepoError::Corrupt {
                    column: "families.faction",
                })
            })
        }
        fn load_bazaar_listings(&self) -> RepoFuture<'_, Vec<LoadedListing>> {
            Box::pin(async {
                Err(RepoError::Corrupt {
                    column: "bazaar_listings.item_snapshot",
                })
            })
        }
    }

    /// Review R1-19: families that cannot be read stop the start (a realm without them would number new families over
    /// the stored ones), after the retries.
    #[test]
    fn families_that_cannot_be_read_stop_the_start() {
        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let loaded = tokio.block_on(load_families(&Unreadable));
        assert!(matches!(loaded, Err(RuntimeError::Families(_))), "{loaded:?}");
    }

    /// Task 8.8 Q9: listings that cannot be read stop the start (a bazaar started empty hides every stored listing
    /// from its buyers and its seller until the next start), after the retries.
    #[test]
    fn bazaar_listings_that_cannot_be_read_stop_the_start() {
        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let content =
            content::load(&std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content")).unwrap();
        let loaded = tokio.block_on(load_listings(&Unreadable, &content));
        assert!(matches!(loaded, Err(RuntimeError::Bazaar(_))), "{loaded:?}");
    }

    fn listing(id: u64, seller: u64) -> realm::Listing {
        realm::Listing {
            id,
            seller: CharacterId::new(seller),
            seller_name: "Seller".into(),
            item_id: ids::ItemInstanceId::new(id),
            vnum: 1,
            item: format!("id={id} vnum=1 amount=1 rarity=0 upgrade=0 lines=0").into(),
            amount: 1,
            sold: 0,
            price: 10,
            package: false,
            medal: false,
            days: 1,
            listed_at: 0,
            expires_at: 1,
            gold_held: 0,
            sale_fee_percent: 5,
            version: 1,
            keys: realm::SearchKeys::default(),
        }
    }

    /// Review R1-5: a seller with a stored listing (here an expired one, not claimed) or one being listed is not
    /// deleted; a character without either is.
    #[test]
    fn a_seller_with_listings_stored_or_reserved_is_not_deleted() {
        let mut realm = realm::Realm::with_listings([listing(100, 1)]);
        assert!(has_bazaar_listings(&realm, CharacterId::new(1)));
        assert!(!has_bazaar_listings(&realm, CharacterId::new(2)));
        let op = realm::BazaarOp {
            kind: realm::BazaarOpKind::List,
            character: CharacterId::new(2),
            listing: 200,
            amount: 1,
            price: 10,
            now: 0,
            max_listings: 30,
            page_size: 30,
            item: Some(Box::new(listing(200, 2))),
            source: None,
            write: realm::RealmWrite::None,
        };
        realm.handle(
            realm::RealmInbound::Request {
                shard: 0,
                request: realm::RealmRequest::Presence(realm::Presence::Entered {
                    character: CharacterId::new(2),
                    profile: Box::new(realm::Profile {
                        name: "Seller".into(),
                        channel: ids::ChannelId::new(1),
                        map: ids::MapId::new(1),
                        level: 10,
                        hero_level: 0,
                        class: ids::Class::Adventurer,
                        gender: ids::Gender::Male,
                        options: 0,
                        muted_until: None,
                        family: None,
                    }),
                }),
            },
            realm::Tick(0),
        );
        let out = realm.handle(
            realm::RealmInbound::Request {
                shard: 0,
                request: realm::RealmRequest::Reserve {
                    character: CharacterId::new(2),
                    op: realm::RealmOp::Bazaar(Box::new(op)),
                },
            },
            realm::Tick(0),
        );
        assert!(
            matches!(
                out.as_slice(),
                [realm::RealmOutbound::ToShard {
                    answer: realm::RealmAnswer::Reserved { .. },
                    ..
                }]
            ),
            "{out:?}"
        );
        assert!(
            has_bazaar_listings(&realm, CharacterId::new(2)),
            "a listing being listed counts"
        );
        assert!(!has_bazaar_listings(&realm, CharacterId::new(3)));
    }

    #[test]
    fn reindex_ignores_older_versions_and_accepts_same_or_newer() {
        let mut latest = None;
        let v2 = content::ContentVersion::new(2);
        let v3 = content::ContentVersion::new(3);
        assert!(super::accept_reindex(&mut latest, v3));
        assert!(
            !super::accept_reindex(&mut latest, v2),
            "older version must not roll back keys"
        );
        assert!(
            super::accept_reindex(&mut latest, v3),
            "repeated same version catches late shards"
        );
        assert!(super::accept_reindex(&mut latest, content::ContentVersion::new(4)));
    }
}
