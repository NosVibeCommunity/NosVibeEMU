//! The realm's mail jobs on the store (`realm::MailJob`, `docs/spec/mail/notes.md`): what its write-behind runs, in
//! order with its writes, and the outcome it gives the realm. A job the store fails is answered as nothing found (a
//! note refused as failed), logged: the realm never waits for an answer that does not come. The reads of a mailbox
//! are retried first; a mailbox that still does not read is answered `LoadFailed`, never empty (that would hide the
//! saved mail until the next entry).

use crate::convert;
use core::future::Future;
use core::time::Duration;
use persistence::{NoteBox, RealmRepository, RepoError, SendNoteError, StoredNote, Timestamp};
use realm::{MailDone, MailJob, MailNotice, NoteContent, NoteLine, NoteList, NoteLook, SentNote};

/// How many times a mailbox read is tried (as the realm's relations load, `realm_host::load`).
const ATTEMPTS: u32 = 5;

/// `read`, tried again after 200, 400, 800 and 1,600 ms while the store fails; the last error when every try failed.
async fn retried<T, F, Fut>(what: &str, character: ids::CharacterId, mut read: F) -> Result<T, RepoError>
where
    F: FnMut() -> Fut,
    Fut: Future<Output = Result<T, RepoError>>,
{
    let mut attempt = 1;
    loop {
        match read().await {
            Ok(value) => return Ok(value),
            Err(error) if attempt == ATTEMPTS => return Err(error),
            Err(error) => {
                tracing::warn!(%error, %character, attempt, what, "a mailbox read failed; retrying");
                tokio::time::sleep(Duration::from_millis(100 << attempt)).await;
                attempt += 1;
            }
        }
    }
}

fn note_box(list: NoteList) -> NoteBox {
    match list {
        NoteList::Inbox => NoteBox::Inbox,
        NoteList::Outbox => NoteBox::Outbox,
    }
}

fn look(look: &persistence::NoteLook) -> NoteLook {
    NoteLook {
        class: look.class,
        gender: look.gender,
        hair_style: look.hair_style,
        hair_color: look.hair_color,
        equipment: look.equipment.as_str().into(),
    }
}

/// A note as `character`'s list shows it.
fn line(note: &StoredNote, character: ids::CharacterId) -> NoteLine {
    let inbox = note.receiver == character;
    NoteLine {
        id: note.id,
        list: if inbox { NoteList::Inbox } else { NoteList::Outbox },
        opened: note.opened,
        sent_at: note.sent_at.unix_micros(),
        other: if inbox { &note.sender_name } else { &note.receiver_name }
            .as_str()
            .into(),
        title: note.title.as_str().into(),
    }
}

/// Runs one job.
pub(crate) async fn run(repository: &dyn RealmRepository, job: MailJob) -> MailDone {
    match job {
        MailJob::Load { character } => {
            let read = async {
                let notes = retried("notes", character, || repository.notes(character)).await?;
                let parcels = retried("parcels", character, || repository.parcels(character)).await?;
                Ok::<_, RepoError>((notes, parcels))
            };
            match read.await {
                Ok((notes, parcels)) => MailDone::Loaded {
                    character,
                    notes: notes.iter().map(|note| line(note, character)).collect(),
                    parcels: parcels.iter().map(convert::loaded_parcel).collect(),
                },
                Err(error) => {
                    tracing::error!(%error, %character, "reading a character's mailbox failed: kept unloaded");
                    MailDone::LoadFailed { character }
                }
            }
        }
        MailJob::Parcels { character } => {
            let parcels = retried("parcels", character, || repository.parcels(character))
                .await
                .unwrap_or_else(|error| {
                    tracing::error!(%error, %character, "reading a character's parcels failed");
                    Vec::new()
                });
            MailDone::Parcels {
                character,
                parcels: parcels.iter().map(convert::loaded_parcel).collect(),
            }
        }
        MailJob::SendNote(note) => {
            let from = note.from;
            let new = persistence::NewNote {
                sender: note.from,
                receiver_name: note.to.to_string(),
                title: note.title.to_string(),
                message: note.message.to_string(),
                look: persistence::NoteLook {
                    class: note.look.class,
                    gender: note.look.gender,
                    hair_style: note.look.hair_style,
                    hair_color: note.look.hair_color,
                    equipment: note.look.equipment.to_string(),
                },
                sent_at: Timestamp::from_unix_micros(note.sent_at),
            };
            let limits = persistence::NoteLimits {
                max_inbox: u32::from(note.limits.max_inbox),
                max_outbox: u32::from(note.limits.max_outbox),
                block_blacklisted: note.limits.block_blacklisted,
            };
            let result = match repository.send_note(new, limits).await {
                Ok(stored) => Ok(SentNote {
                    id: stored.id,
                    sender: stored.sender,
                    receiver: stored.receiver,
                    sender_name: stored.sender_name.into(),
                    receiver_name: stored.receiver_name.into(),
                    title: stored.title.into(),
                    sent_at: stored.sent_at.unix_micros(),
                }),
                Err(SendNoteError::NotFound) => Err(MailNotice::NotFound),
                Err(SendNoteError::ToSelf) => Err(MailNotice::ToSelf),
                Err(SendNoteError::Blacklisted) => Err(MailNotice::Blacklisted),
                Err(SendNoteError::InboxFull) => Err(MailNotice::InboxFull),
                Err(SendNoteError::OutboxFull) => Err(MailNotice::OutboxFull),
                Err(SendNoteError::Repo(error)) => {
                    tracing::error!(%error, %from, "sending a note failed");
                    Err(MailNotice::Failed)
                }
            };
            MailDone::NoteSent { from, result }
        }
        MailJob::OpenNote { character, list, id } => {
            let note = repository
                .open_note(character, note_box(list), id)
                .await
                .unwrap_or_else(|error| {
                    tracing::error!(%error, %character, "opening a note failed");
                    None
                });
            MailDone::Opened {
                character,
                content: note.map(|note| {
                    Box::new(NoteContent {
                        id: note.id,
                        list,
                        look: look(&note.look),
                        sender: note.sender_name.into(),
                        title: note.title.into(),
                        message: note.message.into(),
                    })
                }),
            }
        }
        MailJob::DeleteNote { character, list, id } => {
            let done = repository
                .delete_note(character, note_box(list), id)
                .await
                .unwrap_or_else(|error| {
                    tracing::error!(%error, %character, "deleting a note failed");
                    false
                });
            MailDone::Deleted {
                character,
                list,
                id,
                done,
            }
        }
        MailJob::Find { from, to, vnum, amount } => {
            let receiver = repository.character_by_name(&to).await.unwrap_or_else(|error| {
                tracing::error!(%error, "finding a parcel's receiver failed");
                None
            });
            MailDone::Found {
                from,
                receiver: receiver.map(|(id, name)| (id, name.into_boxed_str())),
                vnum,
                amount,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::run;
    use ids::CharacterId;
    use persistence::{
        LoadedFamilyRows, LoadedListing, NamedRelation, NewNote, NoteBox, NoteLimits, RealmRepository, RealmWrite,
        RelationRow, RepoError, RepoFuture, SendNoteError, StoredNote, StoredParcel,
    };
    use realm::{MailDone, MailJob};
    use std::sync::atomic::{AtomicU32, Ordering};

    /// A store whose notes fail their first `failures` reads (`u32::MAX`: every one); its mailbox is empty.
    struct Flaky {
        failures: u32,
        reads: AtomicU32,
    }

    fn never<T>() -> T {
        unreachable!("only the mailbox is read")
    }

    impl RealmRepository for Flaky {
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
            let read = self.reads.fetch_add(1, Ordering::Relaxed);
            let failed = read < self.failures;
            Box::pin(async move {
                if failed {
                    Err(RepoError::Corrupt { column: "notes.title" })
                } else {
                    Ok(Vec::new())
                }
            })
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
            Box::pin(async { Ok(Vec::new()) })
        }
        fn families(&self) -> RepoFuture<'_, LoadedFamilyRows> {
            never()
        }
        fn load_bazaar_listings(&self) -> RepoFuture<'_, Vec<LoadedListing>> {
            never()
        }
    }

    /// PR #21 review: a mailbox read the store fails is tried again; one that never reads is answered `LoadFailed`
    /// (kept unloaded), never an empty mailbox that would hide the saved mail.
    #[test]
    fn a_mailbox_read_is_retried_and_never_answered_empty_when_it_fails() {
        let tokio = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap();
        let character = CharacterId::new(7);
        let load = |failures| {
            let store = Flaky {
                failures,
                reads: AtomicU32::new(0),
            };
            let done = tokio.block_on(run(&store, MailJob::Load { character }));
            (done, store.reads.into_inner())
        };
        let (done, reads) = load(2);
        assert!(matches!(done, MailDone::Loaded { .. }), "{done:?}");
        assert_eq!(reads, 3);
        let (done, reads) = load(u32::MAX);
        assert_eq!(done, MailDone::LoadFailed { character });
        assert_eq!(reads, 5);
    }
}
