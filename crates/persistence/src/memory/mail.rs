//! The memory store's mail (migration 0009's rules, `crate::mail`): notes and parcels under the store's one lock.

use super::State;
use crate::error::RepoError;
use crate::mail::{NewNote, NoteBox, NoteLimits, NoteLook, SendNoteError, StoredNote, StoredParcel, check_note};
use crate::realm::{EscrowRow, RealmWrite};
use crate::time::Timestamp;
use ids::{CharacterId, ItemInstanceId};
use std::collections::BTreeMap;

/// A `mail_notes` row.
#[derive(Debug, Clone)]
struct Note {
    sender: CharacterId,
    receiver: CharacterId,
    title: String,
    message: String,
    look: NoteLook,
    opened: bool,
    deleted_by_sender: bool,
    deleted_by_receiver: bool,
    sent_at: Timestamp,
}

/// A `mail_parcels` row.
#[derive(Debug, Clone)]
struct Parcel {
    parcel: StoredParcel,
    claimed_at: Option<Timestamp>,
    deleted_at: Option<Timestamp>,
}

impl Parcel {
    const fn is_active(&self) -> bool {
        self.claimed_at.is_none() && self.deleted_at.is_none()
    }
}

/// The mail tables.
#[derive(Debug, Default)]
pub(super) struct Mail {
    notes: BTreeMap<u64, Note>,
    /// The `bigserial`'s last number.
    last_note: u64,
    parcels: BTreeMap<u64, Parcel>,
}

impl Mail {
    /// The parcels neither claimed nor deleted.
    pub(super) fn active_parcels(&self) -> impl Iterator<Item = &StoredParcel> {
        self.parcels.values().filter(|p| p.is_active()).map(|p| &p.parcel)
    }
}

/// The relation code of a blacklisted character (`character_relations.relation_type`).
const BLACKLISTED: i16 = -1;

impl State {
    fn name_of(&self, id: CharacterId) -> String {
        self.characters
            .iter()
            .find(|stored| stored.character.id == id)
            .map(|stored| stored.character.name.as_str().to_owned())
            .unwrap_or_default()
    }

    fn stored_note(&self, id: u64, note: &Note) -> StoredNote {
        StoredNote {
            id,
            sender: note.sender,
            receiver: note.receiver,
            sender_name: self.name_of(note.sender),
            receiver_name: self.name_of(note.receiver),
            title: note.title.clone(),
            message: note.message.clone(),
            look: note.look.clone(),
            opened: note.opened,
            sent_at: note.sent_at,
        }
    }

    pub(super) fn send_note(&mut self, note: NewNote, limits: NoteLimits) -> Result<StoredNote, SendNoteError> {
        check_note(&note)?;
        let receiver = self
            .live_characters()
            .find(|c| c.name.as_str().eq_ignore_ascii_case(&note.receiver_name))
            .map(|c| c.id)
            .ok_or(SendNoteError::NotFound)?;
        if self.live_character(note.sender).is_none() {
            return Err(RepoError::Unstorable {
                column: "mail_notes.sender_id",
            }
            .into());
        }
        if receiver == note.sender {
            return Err(SendNoteError::ToSelf);
        }
        if limits.block_blacklisted && self.relations.get(&(receiver, note.sender)) == Some(&BLACKLISTED) {
            return Err(SendNoteError::Blacklisted);
        }
        let inbox = self
            .mail
            .notes
            .values()
            .filter(|n| n.receiver == receiver && !n.deleted_by_receiver)
            .count();
        if inbox >= limits.max_inbox as usize {
            return Err(SendNoteError::InboxFull);
        }
        let outbox = self
            .mail
            .notes
            .values()
            .filter(|n| n.sender == note.sender && !n.deleted_by_sender)
            .count();
        if outbox >= limits.max_outbox as usize {
            return Err(SendNoteError::OutboxFull);
        }
        self.mail.last_note += 1;
        let id = self.mail.last_note;
        let row = Note {
            sender: note.sender,
            receiver,
            title: note.title,
            message: note.message,
            look: note.look,
            opened: false,
            deleted_by_sender: false,
            deleted_by_receiver: false,
            sent_at: note.sent_at,
        };
        let stored = self.stored_note(id, &row);
        self.mail.notes.insert(id, row);
        Ok(stored)
    }

    pub(super) fn notes(&self, character: CharacterId) -> Vec<StoredNote> {
        let mut found: Vec<StoredNote> = self
            .mail
            .notes
            .iter()
            .filter(|(_, n)| {
                (n.receiver == character && !n.deleted_by_receiver) || (n.sender == character && !n.deleted_by_sender)
            })
            .map(|(&id, n)| self.stored_note(id, n))
            .collect();
        found.sort_by_key(|n| (n.sent_at, n.id));
        found
    }

    fn note_of(&mut self, character: CharacterId, list: NoteBox, id: u64) -> Option<&mut Note> {
        self.mail.notes.get_mut(&id).filter(|n| match list {
            NoteBox::Inbox => n.receiver == character && !n.deleted_by_receiver,
            NoteBox::Outbox => n.sender == character && !n.deleted_by_sender,
        })
    }

    pub(super) fn open_note(&mut self, character: CharacterId, list: NoteBox, id: u64) -> Option<StoredNote> {
        let note = self.note_of(character, list, id)?;
        if list == NoteBox::Inbox {
            note.opened = true;
        }
        let note = note.clone();
        Some(self.stored_note(id, &note))
    }

    pub(super) fn delete_note(&mut self, character: CharacterId, list: NoteBox, id: u64) -> bool {
        let Some(note) = self.note_of(character, list, id) else {
            return false;
        };
        match list {
            NoteBox::Inbox => note.deleted_by_receiver = true,
            NoteBox::Outbox => note.deleted_by_sender = true,
        }
        if note.deleted_by_receiver && note.deleted_by_sender {
            self.mail.notes.remove(&id);
        }
        true
    }

    pub(super) fn parcels(&self, character: CharacterId) -> Vec<StoredParcel> {
        let mut found: Vec<StoredParcel> = self
            .mail
            .parcels
            .values()
            .filter(|p| p.parcel.receiver == character && p.is_active())
            .map(|p| p.parcel.clone())
            .collect();
        found.sort_by_key(|p| (p.created_at, p.id));
        found
    }

    /// Checks a mail write against the store (its keys and the parcel's state).
    pub(super) fn check_mail(&self, write: &RealmWrite) -> Result<(), RepoError> {
        let unstorable = |column| Err(RepoError::Unstorable { column });
        match write {
            RealmWrite::MailParcelCreate(parcel) => {
                if !self.has_character(parcel.receiver) {
                    return unstorable("mail_parcels.receiver_id");
                }
                if self.mail.parcels.contains_key(&parcel.id) {
                    return unstorable("mail_parcels.id");
                }
                if self.active_parcel_of(parcel.item.id).is_some() {
                    return unstorable("mail_parcels.item_id");
                }
                Ok(())
            }
            RealmWrite::MailParcelClaim {
                parcel, receiver, item, ..
            }
            | RealmWrite::MailParcelDelete {
                parcel, receiver, item, ..
            } => {
                let active = self
                    .mail
                    .parcels
                    .get(parcel)
                    .is_some_and(|p| p.is_active() && p.parcel.receiver == *receiver && p.parcel.item.id == *item);
                if active {
                    Ok(())
                } else {
                    unstorable("mail_parcels.claimed_at")
                }
            }
            RealmWrite::None
            | RealmWrite::Relations(_)
            | RealmWrite::Family(_)
            | RealmWrite::BazaarList(_)
            | RealmWrite::BazaarBuy { .. }
            | RealmWrite::BazaarClaim { .. }
            | RealmWrite::BazaarMod { .. } => Ok(()),
        }
    }

    /// Writes a checked mail write.
    pub(super) fn apply_mail(&mut self, write: RealmWrite) {
        match write {
            RealmWrite::MailParcelCreate(parcel) => {
                let receiver = parcel.receiver;
                let deleted_version = usize::try_from(receiver.get())
                    .ok()
                    .and_then(|n| n.checked_sub(1))
                    .and_then(|index| self.characters.get_mut(index))
                    .and_then(|stored| {
                        stored.deleted_at?;
                        stored.character.save_version = stored.character.save_version.saturating_add(1);
                        Some(stored.character.save_version)
                    });
                let parcel_id = parcel.id;
                let at = parcel.created_at;
                let item = parcel.item.clone();
                self.mail.parcels.insert(
                    parcel_id,
                    Parcel {
                        parcel: *parcel,
                        claimed_at: None,
                        deleted_at: deleted_version.map(|_| at),
                    },
                );
                if let Some(version) = deleted_version {
                    for event in crate::mail::deleted_parcel_events(&[(parcel_id, item)], version, at) {
                        self.log(receiver, event);
                    }
                }
            }
            RealmWrite::MailParcelClaim { parcel, at, .. } => {
                if let Some(p) = self.mail.parcels.get_mut(&parcel) {
                    p.claimed_at = Some(at);
                }
            }
            RealmWrite::MailParcelDelete { parcel, at, .. } => {
                if let Some(p) = self.mail.parcels.get_mut(&parcel) {
                    p.deleted_at = Some(at);
                }
            }
            RealmWrite::None
            | RealmWrite::Relations(_)
            | RealmWrite::Family(_)
            | RealmWrite::BazaarList(_)
            | RealmWrite::BazaarBuy { .. }
            | RealmWrite::BazaarClaim { .. }
            | RealmWrite::BazaarMod { .. } => {}
        }
    }

    /// A character deleted at `at` under the save version `version`: its parcels not claimed are deleted with it, their
    /// items received and destroyed (`crate::mail::deleted_parcel_events`).
    pub(super) fn delete_parcels_of(&mut self, character: CharacterId, version: u64, at: Timestamp) {
        let mut settled = Vec::new();
        for (&id, p) in &mut self.mail.parcels {
            if p.parcel.receiver == character && p.is_active() {
                p.deleted_at = Some(at);
                settled.push((id, p.parcel.item.clone()));
            }
        }
        for event in crate::mail::deleted_parcel_events(&settled, version, at) {
            self.log(character, event);
        }
    }

    fn active_parcel_of(&self, item: ItemInstanceId) -> Option<&Parcel> {
        self.mail
            .parcels
            .values()
            .find(|p| p.is_active() && p.parcel.item.id == item)
    }

    /// The escrow rows of the realm audit: the active parcels, by item.
    pub(super) fn mail_escrow(&self) -> Vec<EscrowRow> {
        let mut rows: Vec<EscrowRow> = self
            .mail
            .parcels
            .values()
            .filter(|p| p.is_active())
            .map(|p| EscrowRow {
                table: "mail_parcels",
                item: p.parcel.item.id,
                reference: Some(p.parcel.id.to_string()),
            })
            .collect();
        rows.sort_by_key(|row| row.item);
        rows
    }
}
