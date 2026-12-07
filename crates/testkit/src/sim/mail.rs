//! The simulator's mail tables (`mail_notes`, `mail_parcels`, migration 0009) with the stores' rules
//! (`persistence`'s mail, `docs/spec/mail/`): the realm's mail jobs answered at once, the parcels' rows written with a
//! save, and the active parcels as the realm audit's escrow.

use ids::{CharacterId, ItemInstanceId};
use realm::{
    LoadedParcel, MailDone, MailJob, MailNotice, NoteContent, NoteLine, NoteList, NoteLook, ParcelRow, RealmWrite,
    SentNote,
};
use std::collections::BTreeMap;

#[derive(Clone, Debug, PartialEq, Eq)]
struct Note {
    sender: CharacterId,
    receiver: CharacterId,
    title: Box<str>,
    message: Box<str>,
    look: NoteLook,
    opened: bool,
    deleted_by_sender: bool,
    deleted_by_receiver: bool,
    sent_at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Parcel {
    row: ParcelRow,
    item: ItemInstanceId,
    vnum: u32,
    amount: u16,
    active: bool,
}

/// The mail tables.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SimMail {
    notes: BTreeMap<u64, Note>,
    last_note: u64,
    parcels: BTreeMap<u64, Parcel>,
}

impl SimMail {
    /// Whether a save's realm write fits the tables (a parcel claimed or deleted twice, an item in escrow twice, an
    /// unknown receiver: refused as unstorable, as the stores refuse it).
    pub fn fits(&self, write: &RealmWrite, known: impl Fn(CharacterId) -> bool) -> bool {
        match write {
            RealmWrite::MailParcelCreate(row) => {
                let Some(item) = world::items::item_of_text(&row.item) else {
                    return false;
                };
                known(row.receiver)
                    && !self.parcels.contains_key(&row.id)
                    && !self.parcels.values().any(|p| p.active && p.item == item.id)
            }
            RealmWrite::MailParcelClaim {
                parcel, receiver, item, ..
            }
            | RealmWrite::MailParcelDelete {
                parcel, receiver, item, ..
            } => self
                .parcels
                .get(parcel)
                .is_some_and(|p| p.active && p.row.receiver == *receiver && p.item.get() == *item),
            RealmWrite::None
            | RealmWrite::Relations(_)
            | RealmWrite::Family(_)
            | RealmWrite::BazaarList(_)
            | RealmWrite::BazaarBuy { .. }
            | RealmWrite::BazaarClaim { .. }
            | RealmWrite::BazaarMod { .. } => true,
        }
    }

    /// Writes a fitting write.
    pub fn apply(&mut self, write: &RealmWrite) {
        match write {
            RealmWrite::MailParcelCreate(row) => {
                if let Some(item) = world::items::item_of_text(&row.item) {
                    self.parcels.insert(
                        row.id,
                        Parcel {
                            row: (**row).clone(),
                            item: item.id,
                            vnum: item.vnum.get(),
                            amount: item.amount,
                            active: true,
                        },
                    );
                }
            }
            RealmWrite::MailParcelClaim { parcel, .. } | RealmWrite::MailParcelDelete { parcel, .. } => {
                if let Some(p) = self.parcels.get_mut(parcel) {
                    p.active = false;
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

    /// The active parcels as escrow rows, by item.
    pub fn escrow(&self) -> Vec<persistence::EscrowRow> {
        let mut rows: Vec<persistence::EscrowRow> = self
            .parcels
            .values()
            .filter(|p| p.active)
            .map(|p| persistence::EscrowRow {
                table: "mail_parcels",
                item: p.item,
                reference: Some(p.row.id.to_string()),
            })
            .collect();
        rows.sort_by_key(|row| row.item);
        rows
    }

    fn parcels_of(&self, character: CharacterId) -> Box<[LoadedParcel]> {
        let mut found: Vec<&Parcel> = self
            .parcels
            .values()
            .filter(|p| p.active && p.row.receiver == character)
            .collect();
        found.sort_by_key(|p| (p.row.created_at, p.row.id));
        found
            .into_iter()
            .map(|p| LoadedParcel {
                id: p.row.id,
                sender_name: p.row.sender_name.clone(),
                gift_type: p.row.gift_type,
                created_at: p.row.created_at,
                vnum: p.vnum,
                amount: p.amount,
                item: p.row.item.clone(),
            })
            .collect()
    }

    fn in_list(note: &Note, character: CharacterId, list: NoteList) -> bool {
        match list {
            NoteList::Inbox => note.receiver == character && !note.deleted_by_receiver,
            NoteList::Outbox => note.sender == character && !note.deleted_by_sender,
        }
    }

    /// Runs a realm mail job: `names` the stored characters' names, `blacklists(receiver, sender)` the relations.
    pub fn run(
        &mut self,
        job: MailJob,
        names: &BTreeMap<CharacterId, Box<str>>,
        blacklists: impl Fn(CharacterId, CharacterId) -> bool,
    ) -> MailDone {
        let name = |id: CharacterId| names.get(&id).cloned().unwrap_or_default();
        let by_name = |wanted: &str| {
            names
                .iter()
                .find(|(_, name)| name.eq_ignore_ascii_case(wanted))
                .map(|(&id, name)| (id, name.clone()))
        };
        match job {
            MailJob::Load { character } => {
                let mut notes: Vec<(&u64, &Note)> = self
                    .notes
                    .iter()
                    .filter(|(_, n)| {
                        Self::in_list(n, character, NoteList::Inbox) || Self::in_list(n, character, NoteList::Outbox)
                    })
                    .collect();
                notes.sort_by_key(|&(&id, n)| (n.sent_at, id));
                let notes = notes
                    .into_iter()
                    .map(|(&id, n)| {
                        let inbox = n.receiver == character;
                        NoteLine {
                            id,
                            list: if inbox { NoteList::Inbox } else { NoteList::Outbox },
                            opened: n.opened,
                            sent_at: n.sent_at,
                            other: name(if inbox { n.sender } else { n.receiver }),
                            title: n.title.clone(),
                        }
                    })
                    .collect();
                MailDone::Loaded {
                    character,
                    notes,
                    parcels: self.parcels_of(character),
                }
            }
            MailJob::Parcels { character } => MailDone::Parcels {
                character,
                parcels: self.parcels_of(character),
            },
            MailJob::SendNote(note) => {
                let from = note.from;
                let result = (|| {
                    let (receiver, receiver_name) = by_name(&note.to).ok_or(MailNotice::NotFound)?;
                    if receiver == from {
                        return Err(MailNotice::ToSelf);
                    }
                    if note.limits.block_blacklisted && blacklists(receiver, from) {
                        return Err(MailNotice::Blacklisted);
                    }
                    let inbox = self
                        .notes
                        .values()
                        .filter(|n| Self::in_list(n, receiver, NoteList::Inbox))
                        .count();
                    if inbox >= usize::from(note.limits.max_inbox) {
                        return Err(MailNotice::InboxFull);
                    }
                    let outbox = self
                        .notes
                        .values()
                        .filter(|n| Self::in_list(n, from, NoteList::Outbox))
                        .count();
                    if outbox >= usize::from(note.limits.max_outbox) {
                        return Err(MailNotice::OutboxFull);
                    }
                    self.last_note += 1;
                    self.notes.insert(
                        self.last_note,
                        Note {
                            sender: from,
                            receiver,
                            title: note.title.clone(),
                            message: note.message.clone(),
                            look: note.look.clone(),
                            opened: false,
                            deleted_by_sender: false,
                            deleted_by_receiver: false,
                            sent_at: note.sent_at,
                        },
                    );
                    Ok(SentNote {
                        id: self.last_note,
                        sender: from,
                        receiver,
                        sender_name: name(from),
                        receiver_name,
                        title: note.title.clone(),
                        sent_at: note.sent_at,
                    })
                })();
                MailDone::NoteSent { from, result }
            }
            MailJob::OpenNote { character, list, id } => {
                let content = self
                    .notes
                    .get_mut(&id)
                    .filter(|n| Self::in_list(n, character, list))
                    .map(|n| {
                        if list == NoteList::Inbox {
                            n.opened = true;
                        }
                        Box::new(NoteContent {
                            id,
                            list,
                            look: n.look.clone(),
                            sender: name(n.sender),
                            title: n.title.clone(),
                            message: n.message.clone(),
                        })
                    });
                MailDone::Opened { character, content }
            }
            MailJob::DeleteNote { character, list, id } => {
                let done = match self.notes.get_mut(&id).filter(|n| Self::in_list(n, character, list)) {
                    None => false,
                    Some(n) => {
                        match list {
                            NoteList::Inbox => n.deleted_by_receiver = true,
                            NoteList::Outbox => n.deleted_by_sender = true,
                        }
                        if n.deleted_by_receiver && n.deleted_by_sender {
                            self.notes.remove(&id);
                        }
                        true
                    }
                };
                MailDone::Deleted {
                    character,
                    list,
                    id,
                    done,
                }
            }
            MailJob::Find { from, to, vnum, amount } => MailDone::Found {
                from,
                receiver: by_name(&to),
                vnum,
                amount,
            },
        }
    }
}
