//! The realm's mail jobs on the store (`realm::MailJob`, `docs/spec/mail/notes.md`): what its write-behind runs, in
//! order with its writes, and the outcome it gives the realm. A job the store fails is answered as nothing found (a
//! note refused as failed), logged: the realm never waits for an answer that does not come.

use crate::convert;
use persistence::{NoteBox, RealmRepository, SendNoteError, StoredNote, Timestamp};
use realm::{MailDone, MailJob, MailNotice, NoteContent, NoteLine, NoteList, NoteLook, SentNote};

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
            let notes = repository.notes(character).await.unwrap_or_else(|error| {
                tracing::error!(%error, %character, "reading a character's notes failed: none shown");
                Vec::new()
            });
            let parcels = repository.parcels(character).await.unwrap_or_else(|error| {
                tracing::error!(%error, %character, "reading a character's parcels failed: none shown");
                Vec::new()
            });
            MailDone::Loaded {
                character,
                notes: notes.iter().map(|note| line(note, character)).collect(),
                parcels: parcels.iter().map(convert::loaded_parcel).collect(),
            }
        }
        MailJob::Parcels { character } => {
            let parcels = repository.parcels(character).await.unwrap_or_else(|error| {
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
