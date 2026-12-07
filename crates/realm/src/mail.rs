//! Mail (D165; `docs/spec/mail/notes.md`, `docs/spec/mail/parcels.md`): the players' notes and the system's parcels,
//! as the realm routes and decides them.
//!
//! - **Notes** live in the store alone (`mail_notes`): the realm hands every note action to its write-behind worker
//!   ([`MailJob`] through [`crate::RealmOutbound::Mail`], answered [`MailDone`] in order after every write queued
//!   before it), and routes the outcome to the
//!   players online, on any channel ([`MailAnswer`]). The realm keeps only each sender's last note time (the
//!   cooldown).
//! - **Parcels** are read at each entry into the world with the notes, and kept while the character is online, each
//!   with its per-session number (the client's "fake id", from 1 at each entry). A claim or a delete is reserved
//!   ([`RealmOp::MailParcel`], key `parcel` and the parcel's number) and answered with the item whole, so the
//!   receiver's shard stores it with its save and the parcel's row in one transaction (`SaveWith`, D156). A parcel a
//!   game master makes is reserved for the game master (its save logs the item's `created` and `sent`), and once
//!   stored the receiver's parcels are read again and the new one pushed to it, on any channel.

use crate::directory::Directory;
use crate::msg::{RealmAnswer, RealmAnswerKind, RealmOp, ShardIndex, Tick};
use crate::reservations::Reservations;
use crate::text::{escape, unescape};
use ids::CharacterId;
use std::collections::{BTreeMap, BTreeSet};

/// A list of notes (`post`, `pst`): the notes received or the copies of the notes sent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NoteList {
    /// Received (`1`).
    Inbox,
    /// Sent (`2`).
    Outbox,
}

impl NoteList {
    /// The client's code.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Inbox => 1,
            Self::Outbox => 2,
        }
    }

    /// The list of a code.
    #[must_use]
    pub const fn from_code(code: u8) -> Option<Self> {
        match code {
            1 => Some(Self::Inbox),
            2 => Some(Self::Outbox),
            _ => None,
        }
    }
}

/// The sender's look when it wrote a note (`post 5`).
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct NoteLook {
    /// The class's code.
    pub class: u8,
    /// The gender's code.
    pub gender: u8,
    /// The hair style's code.
    pub hair_style: u8,
    /// The hair colour's code.
    pub hair_color: u8,
    /// The equipment list as the client reads it (`<hat>.<armour>.…`, `-1` for an empty slot).
    pub equipment: Box<str>,
}

/// The limits a note is sent under (`social.toml` `[notes]`, read by the sender's shard).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct NoteLimits {
    /// The most notes an inbox holds.
    pub max_inbox: u16,
    /// The most notes an outbox holds.
    pub max_outbox: u16,
    /// Whether a receiver's blacklist stops notes from the characters on it.
    pub block_blacklisted: bool,
}

/// A note as a list shows it (`post 1`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NoteLine {
    /// Its number.
    pub id: u64,
    /// The list it is in for the player shown.
    pub list: NoteList,
    /// Whether its receiver opened it.
    pub opened: bool,
    /// When it was sent, in microseconds since the Unix epoch.
    pub sent_at: i64,
    /// The other side's name (the sender in an inbox, the receiver in an outbox).
    pub other: Box<str>,
    /// Its title.
    pub title: Box<str>,
}

/// A note opened (`post 5`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NoteContent {
    /// Its number.
    pub id: u64,
    /// The list it is in for the reader.
    pub list: NoteList,
    /// The sender's look when it wrote it.
    pub look: NoteLook,
    /// The sender's name.
    pub sender: Box<str>,
    /// Its title.
    pub title: Box<str>,
    /// Its message.
    pub message: Box<str>,
}

/// A note to send, as the sender's shard checked it (cut to the content's lengths, not to oneself by name).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SendNote {
    /// The sender.
    pub from: CharacterId,
    /// The receiver's name, as typed.
    pub to: Box<str>,
    /// The title.
    pub title: Box<str>,
    /// The message.
    pub message: Box<str>,
    /// The sender's look now.
    pub look: NoteLook,
    /// When (the sender's shard's wall time), in microseconds since the Unix epoch.
    pub sent_at: i64,
    /// The least time between two notes of one sender, in milliseconds.
    pub cooldown_ms: u32,
    /// The limits.
    pub limits: NoteLimits,
}

/// A note the store took.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct SentNote {
    /// Its number.
    pub id: u64,
    /// The sender.
    pub sender: CharacterId,
    /// The receiver.
    pub receiver: CharacterId,
    /// The sender's name.
    pub sender_name: Box<str>,
    /// The receiver's name.
    pub receiver_name: Box<str>,
    /// Its title.
    pub title: Box<str>,
    /// When it was sent.
    pub sent_at: i64,
}

/// A parcel as the store holds it (one neither claimed nor deleted).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct LoadedParcel {
    /// Its number.
    pub id: u64,
    /// Who sent it, as shown.
    pub sender_name: Box<str>,
    /// The client's gift type.
    pub gift_type: u8,
    /// When it was made, in microseconds since the Unix epoch.
    pub created_at: i64,
    /// Its item's definition.
    pub vnum: u32,
    /// How many.
    pub amount: u16,
    /// The item, whole, as `world::items::item_text` writes it.
    pub item: Box<str>,
}

/// A parcel as the client lists it (`parcel 1`).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ParcelLine {
    /// Its number in this session.
    pub fake: u16,
    /// The client's gift type.
    pub gift_type: u8,
    /// When it was made.
    pub created_at: i64,
    /// Who sent it.
    pub sender_name: Box<str>,
    /// Its item's definition.
    pub vnum: u32,
    /// How many.
    pub amount: u16,
}

/// What a player is told about its mail (`info` or a chat line).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum MailNotice {
    /// No character has the name.
    NotFound,
    /// A note to oneself.
    ToSelf,
    /// The receiver blacklists the sender.
    Blacklisted,
    /// The receiver's inbox is full.
    InboxFull,
    /// The sender's outbox is full.
    OutboxFull,
    /// Too soon after the sender's last note.
    Cooldown,
    /// The store failed.
    Failed,
}

/// What the mail system asks the realm.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MailRequest {
    /// `pst 1`: send a note.
    SendNote(Box<SendNote>),
    /// `pst 3`: open a note.
    OpenNote {
        /// The reader.
        character: CharacterId,
        /// Its list.
        list: NoteList,
        /// The note.
        id: u64,
    },
    /// `pst 2`: delete a note from one's list.
    DeleteNote {
        /// Who.
        character: CharacterId,
        /// Its list.
        list: NoteList,
        /// The note.
        id: u64,
    },
    /// `pcl 2`: claim a parcel (answered `Reserved` with [`RealmOp::MailParcel`], or `Refused`).
    Claim {
        /// The receiver.
        character: CharacterId,
        /// The parcel's number in this session.
        fake: u16,
    },
    /// `pcl 5`: delete a parcel (answered as a claim).
    Delete {
        /// The receiver.
        character: CharacterId,
        /// The parcel's number in this session.
        fake: u16,
    },
    /// `mail.parcel`: a game master sends a new item to a character by name (answered `Reserved` to the game master's
    /// shard once the receiver is found, or a notice).
    Parcel {
        /// The game master.
        from: CharacterId,
        /// The receiver's name.
        to: Box<str>,
        /// The item's definition.
        vnum: u32,
        /// How many.
        amount: u16,
    },
}

impl MailRequest {
    /// The character it is for.
    #[must_use]
    pub fn character(&self) -> CharacterId {
        match self {
            Self::SendNote(note) => note.from,
            Self::OpenNote { character, .. }
            | Self::DeleteNote { character, .. }
            | Self::Claim { character, .. }
            | Self::Delete { character, .. } => *character,
            Self::Parcel { from, .. } => *from,
        }
    }
}

/// What a parcel operation does.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ParcelAction {
    /// A game master's parcel is made.
    Create,
    /// The receiver takes the item.
    Claim,
    /// The receiver deletes the parcel and its item.
    Delete,
}

impl ParcelAction {
    const fn name(self) -> &'static str {
        match self {
            Self::Create => "create",
            Self::Claim => "claim",
            Self::Delete => "delete",
        }
    }

    fn of(name: &str) -> Option<Self> {
        Some(match name {
            "create" => Self::Create,
            "claim" => Self::Claim,
            "delete" => Self::Delete,
            _ => return None,
        })
    }
}

/// A parcel operation the realm reserved ([`RealmOp::MailParcel`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ParcelOp {
    /// What it does.
    pub action: ParcelAction,
    /// The parcel's number (for [`ParcelAction::Create`], a number of the realm that only keys the reservation: the
    /// game master's shard numbers the parcel).
    pub id: u64,
    /// Its number in the receiver's session (0 for a creation).
    pub fake: u16,
    /// The receiver.
    pub receiver: CharacterId,
    /// The receiver's name.
    pub receiver_name: Box<str>,
    /// Who sends it, as shown.
    pub sender_name: Box<str>,
    /// The item's definition.
    pub vnum: u32,
    /// How many.
    pub amount: u16,
    /// The item whole (`world::items::item_text`); empty for a creation.
    pub item: Box<str>,
}

/// A parcel's row, written with the game master's save that makes its item ([`crate::RealmWrite::MailParcelCreate`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct ParcelRow {
    /// Its number (a fresh item number of the game master's shard: unique across shards).
    pub id: u64,
    /// The receiver.
    pub receiver: CharacterId,
    /// Who sent it, as shown.
    pub sender_name: Box<str>,
    /// The client's gift type.
    pub gift_type: u8,
    /// When it was made, in microseconds since the Unix epoch.
    pub created_at: i64,
    /// The item whole (`world::items::item_text`).
    pub item: Box<str>,
}

/// The gift type of a parcel the system sends: normal (`4`; the item shop's is `1`).
///
/// Source: reference servers, the mail gift type (item shop 1, normal 4).
pub const GIFT_NORMAL: u8 = 4;

/// A parcel row, one word.
#[must_use]
pub fn row_text(row: &ParcelRow) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}",
        row.id,
        row.receiver.get(),
        esc(&row.sender_name),
        row.gift_type,
        row.created_at,
        esc(&row.item)
    )
}

/// A parcel row as [`row_text`] writes it.
#[must_use]
pub fn row_of(text: &str) -> Option<ParcelRow> {
    let &[id, receiver, sender, gift, created, item] = parts(text).as_slice() else {
        return None;
    };
    Some(ParcelRow {
        id: n(id)?,
        receiver: c(receiver)?,
        sender_name: s(sender)?,
        gift_type: n(gift)?,
        created_at: n(created)?,
        item: s(item)?,
    })
}

/// What the realm's write-behind does for mail, in order with its writes ([`RealmOutbound::Mail`]).
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MailJob {
    /// Read a character's notes and parcels (it entered the world).
    Load {
        /// The character.
        character: CharacterId,
    },
    /// Send a note.
    SendNote(Box<SendNote>),
    /// Open a note.
    OpenNote {
        /// The reader.
        character: CharacterId,
        /// Its list.
        list: NoteList,
        /// The note.
        id: u64,
    },
    /// Delete a note from one side.
    DeleteNote {
        /// Who.
        character: CharacterId,
        /// Its list.
        list: NoteList,
        /// The note.
        id: u64,
    },
    /// Find a game master's parcel's receiver by name.
    Find {
        /// The game master.
        from: CharacterId,
        /// The name.
        to: Box<str>,
        /// The item's definition.
        vnum: u32,
        /// How many.
        amount: u16,
    },
    /// Read a character's parcels again (a parcel for it was stored).
    Parcels {
        /// The character.
        character: CharacterId,
    },
}

/// What the realm's write-behind answers a [`MailJob`] ([`crate::RealmInbound::Mail`]). Never refused.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MailDone {
    /// A character's notes and parcels.
    Loaded {
        /// The character.
        character: CharacterId,
        /// Its notes, by date.
        notes: Box<[NoteLine]>,
        /// Its parcels, by date.
        parcels: Box<[LoadedParcel]>,
    },
    /// A note was sent, or refused.
    NoteSent {
        /// The sender.
        from: CharacterId,
        /// The note, or why not.
        result: Result<SentNote, MailNotice>,
    },
    /// A note was opened (`None`: the reader has no such note).
    Opened {
        /// The reader.
        character: CharacterId,
        /// What it reads.
        content: Option<Box<NoteContent>>,
    },
    /// A note was deleted from one side.
    Deleted {
        /// Who.
        character: CharacterId,
        /// Its list.
        list: NoteList,
        /// The note.
        id: u64,
        /// Whether it had it.
        done: bool,
    },
    /// A game master's parcel's receiver, if found.
    Found {
        /// The game master.
        from: CharacterId,
        /// The receiver and its name as stored.
        receiver: Option<(CharacterId, Box<str>)>,
        /// The item's definition.
        vnum: u32,
        /// How many.
        amount: u16,
    },
    /// A character's parcels, read again.
    Parcels {
        /// The character.
        character: CharacterId,
        /// Its parcels, by date.
        parcels: Box<[LoadedParcel]>,
    },
    /// Reading a character's notes or parcels at its entry failed after retries: its mailbox stays unloaded (nothing
    /// shown, no parcel numbered; never an empty list that would hide saved mail), and its next entry reads again.
    LoadFailed {
        /// The character.
        character: CharacterId,
    },
}

/// What the realm answers the mail system of a shard.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum MailAnswer {
    /// A player's notes at its entry (`post 1` each).
    Notes {
        /// The player.
        to: CharacterId,
        /// Its notes, by date.
        notes: Box<[NoteLine]>,
    },
    /// A note arrived in a list (`post 1`): the sender's outbox copy, the receiver's inbox.
    Note {
        /// The player.
        to: CharacterId,
        /// The note.
        line: NoteLine,
    },
    /// A note opened (`post 5`).
    Content {
        /// The reader.
        to: CharacterId,
        /// The note.
        content: Box<NoteContent>,
    },
    /// A note deleted from a list (`post 2`).
    NoteDeleted {
        /// The player.
        to: CharacterId,
        /// The list.
        list: NoteList,
        /// The note.
        id: u64,
    },
    /// Parcels for a player (`parcel 1` each): at its entry (`login`, with the count line) or as they arrive.
    Parcels {
        /// The player.
        to: CharacterId,
        /// The parcels.
        parcels: Box<[ParcelLine]>,
        /// Whether these are its entry's.
        login: bool,
    },
    /// Something to tell a player.
    Notice {
        /// The player.
        to: CharacterId,
        /// What.
        notice: MailNotice,
    },
}

impl MailAnswer {
    /// The character it is for.
    #[must_use]
    pub const fn character(&self) -> CharacterId {
        match self {
            Self::Notes { to, .. }
            | Self::Note { to, .. }
            | Self::Content { to, .. }
            | Self::NoteDeleted { to, .. }
            | Self::Parcels { to, .. }
            | Self::Notice { to, .. } => *to,
        }
    }
}

/// The realm's mail state: the senders' last note times, and the parcels of the characters online.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Mail {
    last_note: BTreeMap<CharacterId, Tick>,
    parcels: BTreeMap<CharacterId, Vec<(u16, LoadedParcel)>>,
    next_fake: BTreeMap<CharacterId, u16>,
    /// The parcels claimed or deleted while their receiver is online (R1-4): a read of its parcels that started before
    /// the claim or the deletion was stored (an entry's, a refresh's) still holds them, and must not list them again.
    settled: BTreeMap<CharacterId, BTreeSet<u64>>,
    created: u64,
}

/// What a mail step does: answers to route by character, and jobs for the write-behind.
#[derive(Debug, Default)]
pub struct MailOut {
    /// Answers, in order.
    pub answers: Vec<RealmAnswer>,
    /// Jobs, in order.
    pub jobs: Vec<MailJob>,
}

impl MailOut {
    fn tell(&mut self, answer: MailAnswer) {
        self.answers.push(RealmAnswer::Mail(answer));
    }
}

impl Mail {
    /// A character entered the world: its parcel numbers start again, and its notes and parcels are read.
    pub fn entered(&mut self, character: CharacterId, out: &mut MailOut) {
        self.parcels.remove(&character);
        self.next_fake.remove(&character);
        out.jobs.push(MailJob::Load { character });
    }

    /// A character left the world.
    pub fn left(&mut self, character: CharacterId) {
        self.parcels.remove(&character);
        self.next_fake.remove(&character);
        self.settled.remove(&character);
    }

    fn number(&mut self, character: CharacterId, parcels: &[LoadedParcel]) -> Vec<ParcelLine> {
        let mut lines = Vec::with_capacity(parcels.len());
        let settled = self.settled.get(&character);
        for parcel in parcels {
            // A read older than the claim or the deletion that settled it (R1-4).
            if settled.is_some_and(|ids| ids.contains(&parcel.id)) {
                continue;
            }
            let held = self.parcels.entry(character).or_default();
            if held.iter().any(|(_, p)| p.id == parcel.id) {
                continue;
            }
            let next = self.next_fake.entry(character).or_insert(0);
            *next = next.saturating_add(1);
            let fake = *next;
            held.push((fake, parcel.clone()));
            lines.push(ParcelLine {
                fake,
                gift_type: parcel.gift_type,
                created_at: parcel.created_at,
                sender_name: parcel.sender_name.clone(),
                vnum: parcel.vnum,
                amount: parcel.amount,
            });
        }
        lines
    }

    /// A shard's request.
    #[expect(
        clippy::too_many_arguments,
        reason = "the realm's parts a mail request reads and writes"
    )]
    pub fn request(
        &mut self,
        directory: &Directory,
        reservations: &mut Reservations,
        shard: ShardIndex,
        request: &MailRequest,
        now: Tick,
        reserved: &mut u64,
        out: &mut MailOut,
    ) {
        match request {
            MailRequest::SendNote(note) => {
                let cooling = self
                    .last_note
                    .get(&note.from)
                    .is_some_and(|&last| now.0 < last.0.saturating_add(u64::from(note.cooldown_ms)));
                if cooling {
                    out.tell(MailAnswer::Notice {
                        to: note.from,
                        notice: MailNotice::Cooldown,
                    });
                    return;
                }
                self.last_note.insert(note.from, now);
                out.jobs.push(MailJob::SendNote(note.clone()));
            }
            MailRequest::OpenNote { character, list, id } => out.jobs.push(MailJob::OpenNote {
                character: *character,
                list: *list,
                id: *id,
            }),
            MailRequest::DeleteNote { character, list, id } => out.jobs.push(MailJob::DeleteNote {
                character: *character,
                list: *list,
                id: *id,
            }),
            MailRequest::Claim { character, fake } | MailRequest::Delete { character, fake } => {
                let action = if matches!(request, MailRequest::Claim { .. }) {
                    ParcelAction::Claim
                } else {
                    ParcelAction::Delete
                };
                let Some(entry) = directory.get(*character).filter(|entry| entry.shard == shard) else {
                    out.answers.push(RealmAnswer::Refused {
                        character: *character,
                        kind: RealmAnswerKind::Mail,
                        why: crate::msg::Refusal::Absent,
                    });
                    return;
                };
                // A number this session never had: nothing to do (the client's own mistake).
                let Some((_, parcel)) = self
                    .parcels
                    .get(character)
                    .and_then(|held| held.iter().find(|(f, _)| f == fake))
                else {
                    return;
                };
                let op = RealmOp::MailParcel(Box::new(ParcelOp {
                    action,
                    id: parcel.id,
                    fake: *fake,
                    receiver: *character,
                    receiver_name: entry.profile.name.clone(),
                    sender_name: parcel.sender_name.clone(),
                    vnum: parcel.vnum,
                    amount: parcel.amount,
                    item: parcel.item.clone(),
                }));
                out.answers
                    .push(reserve(reservations, shard, *character, op, now, reserved));
            }
            MailRequest::Parcel { from, to, vnum, amount } => match directory.by_name(to) {
                Some((receiver, entry)) => {
                    let found = Some((receiver, entry.profile.name.clone()));
                    self.found(
                        directory,
                        reservations,
                        *from,
                        found,
                        *vnum,
                        *amount,
                        now,
                        reserved,
                        out,
                    );
                }
                None => out.jobs.push(MailJob::Find {
                    from: *from,
                    to: to.clone(),
                    vnum: *vnum,
                    amount: *amount,
                }),
            },
        }
    }

    /// A game master's parcel's receiver: reserved for the game master on its shard, or it is told.
    #[expect(clippy::too_many_arguments, reason = "the realm's parts a creation reads and writes")]
    fn found(
        &mut self,
        directory: &Directory,
        reservations: &mut Reservations,
        from: CharacterId,
        receiver: Option<(CharacterId, Box<str>)>,
        vnum: u32,
        amount: u16,
        now: Tick,
        reserved: &mut u64,
        out: &mut MailOut,
    ) {
        let Some(gm) = directory.get(from) else {
            return;
        };
        let Some((receiver, receiver_name)) = receiver else {
            out.tell(MailAnswer::Notice {
                to: from,
                notice: MailNotice::NotFound,
            });
            return;
        };
        self.created += 1;
        let op = RealmOp::MailParcel(Box::new(ParcelOp {
            action: ParcelAction::Create,
            id: self.created,
            fake: 0,
            receiver,
            receiver_name,
            sender_name: gm.profile.name.clone(),
            vnum,
            amount,
            item: Box::default(),
        }));
        out.answers
            .push(reserve(reservations, gm.shard, from, op, now, reserved));
    }

    /// The write-behind's answer.
    pub fn done(
        &mut self,
        directory: &Directory,
        reservations: &mut Reservations,
        done: &MailDone,
        now: Tick,
        reserved: &mut u64,
        out: &mut MailOut,
    ) {
        match done {
            MailDone::Loaded {
                character,
                notes,
                parcels,
            } => {
                if directory.get(*character).is_none() {
                    return;
                }
                self.parcels.remove(character);
                self.next_fake.remove(character);
                out.tell(MailAnswer::Notes {
                    to: *character,
                    notes: notes.clone(),
                });
                let lines = self.number(*character, parcels);
                out.tell(MailAnswer::Parcels {
                    to: *character,
                    parcels: lines.into_boxed_slice(),
                    login: true,
                });
            }
            MailDone::LoadFailed { character } => {
                self.parcels.remove(character);
                self.next_fake.remove(character);
            }
            MailDone::Parcels { character, parcels } => {
                if directory.get(*character).is_none() {
                    return;
                }
                let lines = self.number(*character, parcels);
                if !lines.is_empty() {
                    out.tell(MailAnswer::Parcels {
                        to: *character,
                        parcels: lines.into_boxed_slice(),
                        login: false,
                    });
                }
            }
            MailDone::NoteSent { from, result } => match result {
                Err(notice) => out.tell(MailAnswer::Notice {
                    to: *from,
                    notice: *notice,
                }),
                Ok(note) => {
                    out.tell(MailAnswer::Note {
                        to: note.sender,
                        line: NoteLine {
                            id: note.id,
                            list: NoteList::Outbox,
                            opened: false,
                            sent_at: note.sent_at,
                            other: note.receiver_name.clone(),
                            title: note.title.clone(),
                        },
                    });
                    out.tell(MailAnswer::Note {
                        to: note.receiver,
                        line: NoteLine {
                            id: note.id,
                            list: NoteList::Inbox,
                            opened: false,
                            sent_at: note.sent_at,
                            other: note.sender_name.clone(),
                            title: note.title.clone(),
                        },
                    });
                }
            },
            MailDone::Opened { character, content } => {
                if let Some(content) = content {
                    out.tell(MailAnswer::Content {
                        to: *character,
                        content: content.clone(),
                    });
                }
            }
            MailDone::Deleted {
                character,
                list,
                id,
                done,
            } => {
                if *done {
                    out.tell(MailAnswer::NoteDeleted {
                        to: *character,
                        list: *list,
                        id: *id,
                    });
                }
            }
            MailDone::Found {
                from,
                receiver,
                vnum,
                amount,
            } => self.found(
                directory,
                reservations,
                *from,
                receiver.clone(),
                *vnum,
                *amount,
                now,
                reserved,
                out,
            ),
        }
    }

    /// A parcel operation was stored: a claimed or deleted parcel leaves its receiver's list; a new one is read for
    /// its receiver when it is online.
    pub fn stored(&mut self, directory: &Directory, op: &ParcelOp, out: &mut MailOut) {
        match op.action {
            ParcelAction::Claim | ParcelAction::Delete => {
                if let Some(held) = self.parcels.get_mut(&op.receiver) {
                    held.retain(|(_, parcel)| parcel.id != op.id);
                }
                // Remembered while the receiver is online, so a read in flight cannot list it again (R1-4).
                if directory.get(op.receiver).is_some() {
                    self.settled.entry(op.receiver).or_default().insert(op.id);
                }
            }
            ParcelAction::Create => {
                if directory.get(op.receiver).is_some() {
                    out.jobs.push(MailJob::Parcels { character: op.receiver });
                }
            }
        }
    }

    /// The parcels held for a character online, with their numbers (the recorder's snapshot, tests).
    pub fn parcels_of(&self, character: CharacterId) -> impl Iterator<Item = (u16, &LoadedParcel)> {
        self.parcels
            .get(&character)
            .into_iter()
            .flat_map(|held| held.iter().map(|(fake, parcel)| (*fake, parcel)))
    }
}

/// Reserves `op` for `character` (on `shard`): the answer.
fn reserve(
    reservations: &mut Reservations,
    shard: ShardIndex,
    character: CharacterId,
    op: RealmOp,
    now: Tick,
    reserved: &mut u64,
) -> RealmAnswer {
    let kind = op.answer_kind();
    match reservations.reserve(shard, character, op.clone(), now) {
        Ok(op_id) => {
            *reserved += 1;
            RealmAnswer::Reserved { character, op_id, op }
        }
        Err(why) => RealmAnswer::Refused { character, kind, why },
    }
}

/// An answer's routing: to the shard of its character.
#[must_use]
pub fn route(directory: &Directory, answer: RealmAnswer) -> Option<(ShardIndex, RealmAnswer)> {
    let character = answer.character()?;
    let entry = directory.get(character)?;
    Some((entry.shard, answer))
}

// ---- Text (the recorder's, `crate::text`): every part escaped, parts joined by `:`, list entries by `+`. ----

fn esc(text: &str) -> String {
    escape(text)
}

fn parts(text: &str) -> Vec<&str> {
    text.split(':').collect()
}

fn s(part: &str) -> Option<Box<str>> {
    unescape(part).map(String::into_boxed_str)
}

fn n<T: core::str::FromStr>(part: &str) -> Option<T> {
    part.parse().ok()
}

fn c(part: &str) -> Option<CharacterId> {
    n(part).map(CharacterId::new)
}

fn flag(part: &str) -> Option<bool> {
    match part {
        "0" => Some(false),
        "1" => Some(true),
        _ => None,
    }
}

fn list<T>(items: &[T], write: impl Fn(&T) -> String) -> String {
    if items.is_empty() {
        return "-".to_owned();
    }
    items.iter().map(write).collect::<Vec<_>>().join("+")
}

fn list_of<T>(text: &str, read: impl Fn(&str) -> Option<T>) -> Option<Box<[T]>> {
    if text == "-" {
        return Some(Box::new([]));
    }
    text.split('+').map(read).collect()
}

fn look_text(look: &NoteLook) -> String {
    format!(
        "{}:{}:{}:{}:{}",
        look.class,
        look.gender,
        look.hair_style,
        look.hair_color,
        esc(&look.equipment)
    )
}

fn look_of(p: &[&str]) -> Option<NoteLook> {
    let &[class, gender, hair_style, hair_color, equipment] = p else {
        return None;
    };
    Some(NoteLook {
        class: n(class)?,
        gender: n(gender)?,
        hair_style: n(hair_style)?,
        hair_color: n(hair_color)?,
        equipment: s(equipment)?,
    })
}

fn send_text(note: &SendNote) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}:{}:{}:{}:{}",
        note.from.get(),
        esc(&note.to),
        esc(&note.title),
        esc(&note.message),
        note.sent_at,
        note.cooldown_ms,
        note.limits.max_inbox,
        note.limits.max_outbox,
        u8::from(note.limits.block_blacklisted),
        look_text(&note.look)
    )
}

fn send_of(text: &str) -> Option<Box<SendNote>> {
    let p = parts(text);
    let (head, look) = p.split_at_checked(9)?;
    let &[from, to, title, message, sent_at, cooldown, inbox, outbox, block] = head else {
        return None;
    };
    Some(Box::new(SendNote {
        from: c(from)?,
        to: s(to)?,
        title: s(title)?,
        message: s(message)?,
        look: look_of(look)?,
        sent_at: n(sent_at)?,
        cooldown_ms: n(cooldown)?,
        limits: NoteLimits {
            max_inbox: n(inbox)?,
            max_outbox: n(outbox)?,
            block_blacklisted: flag(block)?,
        },
    }))
}

fn line_text(line: &NoteLine) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}",
        line.id,
        line.list.code(),
        u8::from(line.opened),
        line.sent_at,
        esc(&line.other),
        esc(&line.title)
    )
}

fn line_of(text: &str) -> Option<NoteLine> {
    let &[id, list, opened, sent_at, other, title] = parts(text).as_slice() else {
        return None;
    };
    Some(NoteLine {
        id: n(id)?,
        list: NoteList::from_code(n(list)?)?,
        opened: flag(opened)?,
        sent_at: n(sent_at)?,
        other: s(other)?,
        title: s(title)?,
    })
}

fn content_text(content: &NoteContent) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}",
        content.id,
        content.list.code(),
        esc(&content.sender),
        esc(&content.title),
        esc(&content.message),
        look_text(&content.look)
    )
}

fn content_of(text: &str) -> Option<Box<NoteContent>> {
    let p = parts(text);
    let (head, look) = p.split_at_checked(5)?;
    let &[id, list, sender, title, message] = head else {
        return None;
    };
    Some(Box::new(NoteContent {
        id: n(id)?,
        list: NoteList::from_code(n(list)?)?,
        look: look_of(look)?,
        sender: s(sender)?,
        title: s(title)?,
        message: s(message)?,
    }))
}

fn parcel_text(parcel: &LoadedParcel) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}:{}",
        parcel.id,
        esc(&parcel.sender_name),
        parcel.gift_type,
        parcel.created_at,
        parcel.vnum,
        parcel.amount,
        esc(&parcel.item)
    )
}

fn parcel_of(text: &str) -> Option<LoadedParcel> {
    let &[id, sender, gift, created, vnum, amount, item] = parts(text).as_slice() else {
        return None;
    };
    Some(LoadedParcel {
        id: n(id)?,
        sender_name: s(sender)?,
        gift_type: n(gift)?,
        created_at: n(created)?,
        vnum: n(vnum)?,
        amount: n(amount)?,
        item: s(item)?,
    })
}

fn parcel_line_text(line: &ParcelLine) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}",
        line.fake,
        line.gift_type,
        line.created_at,
        esc(&line.sender_name),
        line.vnum,
        line.amount
    )
}

fn parcel_line_of(text: &str) -> Option<ParcelLine> {
    let &[fake, gift, created, sender, vnum, amount] = parts(text).as_slice() else {
        return None;
    };
    Some(ParcelLine {
        fake: n(fake)?,
        gift_type: n(gift)?,
        created_at: n(created)?,
        sender_name: s(sender)?,
        vnum: n(vnum)?,
        amount: n(amount)?,
    })
}

fn notice_text(notice: &MailNotice) -> &'static str {
    match notice {
        MailNotice::NotFound => "not_found",
        MailNotice::ToSelf => "to_self",
        MailNotice::Blacklisted => "blacklisted",
        MailNotice::InboxFull => "inbox_full",
        MailNotice::OutboxFull => "outbox_full",
        MailNotice::Cooldown => "cooldown",
        MailNotice::Failed => "failed",
    }
}

fn notice_of(text: &str) -> Option<MailNotice> {
    Some(match text {
        "not_found" => MailNotice::NotFound,
        "to_self" => MailNotice::ToSelf,
        "blacklisted" => MailNotice::Blacklisted,
        "inbox_full" => MailNotice::InboxFull,
        "outbox_full" => MailNotice::OutboxFull,
        "cooldown" => MailNotice::Cooldown,
        "failed" => MailNotice::Failed,
        _ => return None,
    })
}

/// A parcel operation, one word.
#[must_use]
pub fn op_text(op: &ParcelOp) -> String {
    format!(
        "{}:{}:{}:{}:{}:{}:{}:{}:{}",
        op.action.name(),
        op.id,
        op.fake,
        op.receiver.get(),
        esc(&op.receiver_name),
        esc(&op.sender_name),
        op.vnum,
        op.amount,
        esc(&op.item)
    )
}

/// A parcel operation as [`op_text`] writes it.
#[must_use]
pub fn op_of(text: &str) -> Option<ParcelOp> {
    let &[
        action,
        id,
        fake,
        receiver,
        receiver_name,
        sender_name,
        vnum,
        amount,
        item,
    ] = parts(text).as_slice()
    else {
        return None;
    };
    Some(ParcelOp {
        action: ParcelAction::of(action)?,
        id: n(id)?,
        fake: n(fake)?,
        receiver: c(receiver)?,
        receiver_name: s(receiver_name)?,
        sender_name: s(sender_name)?,
        vnum: n(vnum)?,
        amount: n(amount)?,
        item: s(item)?,
    })
}

/// A mail request, as words after `mail`.
#[must_use]
pub fn request_text(request: &MailRequest) -> String {
    match request {
        MailRequest::SendNote(note) => format!("send {}", send_text(note)),
        MailRequest::OpenNote { character, list, id } => {
            format!("open {}:{}:{id}", character.get(), list.code())
        }
        MailRequest::DeleteNote { character, list, id } => {
            format!("delete_note {}:{}:{id}", character.get(), list.code())
        }
        MailRequest::Claim { character, fake } => format!("claim {}:{fake}", character.get()),
        MailRequest::Delete { character, fake } => format!("delete {}:{fake}", character.get()),
        MailRequest::Parcel { from, to, vnum, amount } => {
            format!("parcel {}:{}:{vnum}:{amount}", from.get(), esc(to))
        }
    }
}

fn note_ref(text: &str) -> Option<(CharacterId, NoteList, u64)> {
    let &[character, list, id] = parts(text).as_slice() else {
        return None;
    };
    Some((c(character)?, NoteList::from_code(n(list)?)?, n(id)?))
}

/// A mail request as [`request_text`] writes it.
#[must_use]
pub fn request_of(words: &[&str]) -> Option<MailRequest> {
    let &[name, body] = words else {
        return None;
    };
    Some(match name {
        "send" => MailRequest::SendNote(send_of(body)?),
        "open" => {
            let (character, list, id) = note_ref(body)?;
            MailRequest::OpenNote { character, list, id }
        }
        "delete_note" => {
            let (character, list, id) = note_ref(body)?;
            MailRequest::DeleteNote { character, list, id }
        }
        "claim" | "delete" => {
            let (character, fake) = body.split_once(':')?;
            let (character, fake) = (c(character)?, n(fake)?);
            if name == "claim" {
                MailRequest::Claim { character, fake }
            } else {
                MailRequest::Delete { character, fake }
            }
        }
        "parcel" => {
            let &[from, to, vnum, amount] = parts(body).as_slice() else {
                return None;
            };
            MailRequest::Parcel {
                from: c(from)?,
                to: s(to)?,
                vnum: n(vnum)?,
                amount: n(amount)?,
            }
        }
        _ => return None,
    })
}

/// A mail answer, as words after `mail`.
#[must_use]
pub fn answer_text(answer: &MailAnswer) -> String {
    match answer {
        MailAnswer::Notes { to, notes } => format!("notes {} {}", to.get(), list(notes, line_text)),
        MailAnswer::Note { to, line } => format!("note {} {}", to.get(), line_text(line)),
        MailAnswer::Content { to, content } => format!("content {} {}", to.get(), content_text(content)),
        MailAnswer::NoteDeleted { to, list, id } => format!("note_deleted {} {}:{id}", to.get(), list.code()),
        MailAnswer::Parcels { to, parcels, login } => format!(
            "parcels {} {}:{}",
            to.get(),
            u8::from(*login),
            list(parcels, parcel_line_text)
        ),
        MailAnswer::Notice { to, notice } => format!("notice {} {}", to.get(), notice_text(notice)),
    }
}

/// A mail answer as [`answer_text`] writes it.
#[must_use]
pub fn answer_of(words: &[&str]) -> Option<MailAnswer> {
    let &[name, to, body] = words else {
        return None;
    };
    let to = c(to)?;
    Some(match name {
        "notes" => MailAnswer::Notes {
            to,
            notes: list_of(body, line_of)?,
        },
        "note" => MailAnswer::Note {
            to,
            line: line_of(body)?,
        },
        "content" => MailAnswer::Content {
            to,
            content: content_of(body)?,
        },
        "note_deleted" => {
            let (list, id) = body.split_once(':')?;
            MailAnswer::NoteDeleted {
                to,
                list: NoteList::from_code(n(list)?)?,
                id: n(id)?,
            }
        }
        "parcels" => {
            let (login, parcels) = body.split_once(':')?;
            MailAnswer::Parcels {
                to,
                parcels: list_of(parcels, parcel_line_of)?,
                login: flag(login)?,
            }
        }
        "notice" => MailAnswer::Notice {
            to,
            notice: notice_of(body)?,
        },
        _ => return None,
    })
}

/// A write-behind's answer, as words after `mailed`.
#[must_use]
pub fn done_text(done: &MailDone) -> String {
    match done {
        MailDone::Loaded {
            character,
            notes,
            parcels,
        } => format!(
            "loaded {} {} {}",
            character.get(),
            list(notes, line_text),
            list(parcels, parcel_text)
        ),
        MailDone::NoteSent { from, result } => match result {
            Ok(note) => format!(
                "sent {} {}:{}:{}:{}:{}:{}:{}",
                from.get(),
                note.id,
                note.sender.get(),
                note.receiver.get(),
                esc(&note.sender_name),
                esc(&note.receiver_name),
                esc(&note.title),
                note.sent_at
            ),
            Err(notice) => format!("refused {} {}", from.get(), notice_text(notice)),
        },
        MailDone::Opened { character, content } => format!(
            "opened {} {}",
            character.get(),
            content.as_deref().map_or_else(|| "-".to_owned(), content_text)
        ),
        MailDone::Deleted {
            character,
            list,
            id,
            done,
        } => format!("deleted {} {}:{id}:{}", character.get(), list.code(), u8::from(*done)),
        MailDone::Found {
            from,
            receiver,
            vnum,
            amount,
        } => format!(
            "found {} {}:{}:{vnum}:{amount}",
            from.get(),
            receiver
                .as_ref()
                .map_or_else(|| "-".to_owned(), |(r, _)| r.get().to_string()),
            receiver.as_ref().map_or_else(|| "-".to_owned(), |(_, name)| esc(name)),
        ),
        MailDone::Parcels { character, parcels } => {
            format!("parcels {} {}", character.get(), list(parcels, parcel_text))
        }
        MailDone::LoadFailed { character } => format!("load_failed {}", character.get()),
    }
}

/// A write-behind's answer as [`done_text`] writes it.
#[must_use]
pub fn done_of(words: &[&str]) -> Option<MailDone> {
    let (&name, rest) = words.split_first()?;
    let (&who, rest) = rest.split_first()?;
    let who = c(who)?;
    Some(match (name, rest) {
        ("loaded", &[notes, parcels]) => MailDone::Loaded {
            character: who,
            notes: list_of(notes, line_of)?,
            parcels: list_of(parcels, parcel_of)?,
        },
        ("sent", &[body]) => {
            let &[id, sender, receiver, sender_name, receiver_name, title, sent_at] = parts(body).as_slice() else {
                return None;
            };
            MailDone::NoteSent {
                from: who,
                result: Ok(SentNote {
                    id: n(id)?,
                    sender: c(sender)?,
                    receiver: c(receiver)?,
                    sender_name: s(sender_name)?,
                    receiver_name: s(receiver_name)?,
                    title: s(title)?,
                    sent_at: n(sent_at)?,
                }),
            }
        }
        ("refused", &[notice]) => MailDone::NoteSent {
            from: who,
            result: Err(notice_of(notice)?),
        },
        ("opened", &[body]) => MailDone::Opened {
            character: who,
            content: if body == "-" { None } else { Some(content_of(body)?) },
        },
        ("deleted", &[body]) => {
            let &[list, id, done] = parts(body).as_slice() else {
                return None;
            };
            MailDone::Deleted {
                character: who,
                list: NoteList::from_code(n(list)?)?,
                id: n(id)?,
                done: flag(done)?,
            }
        }
        ("found", &[body]) => {
            let &[receiver, name, vnum, amount] = parts(body).as_slice() else {
                return None;
            };
            let receiver = if receiver == "-" {
                None
            } else {
                Some((c(receiver)?, s(name)?))
            };
            MailDone::Found {
                from: who,
                receiver,
                vnum: n(vnum)?,
                amount: n(amount)?,
            }
        }
        ("parcels", &[parcels]) => MailDone::Parcels {
            character: who,
            parcels: list_of(parcels, parcel_of)?,
        },
        ("load_failed", &[]) => MailDone::LoadFailed { character: who },
        _ => return None,
    })
}

/// The mail state as recording lines (`mail_note <character> <at>`, `mail_parcel <character> <fake> <parcel>`,
/// `mail_next <character> <fake>`, `mail_created <n>`).
#[must_use]
pub fn state_text(mail: &Mail) -> Vec<String> {
    let mut lines = Vec::new();
    for (character, at) in &mail.last_note {
        lines.push(format!("mail_note {} {}", character.get(), at.0));
    }
    for (character, held) in &mail.parcels {
        for (fake, parcel) in held {
            lines.push(format!(
                "mail_parcel {} {fake} {}",
                character.get(),
                parcel_text(parcel)
            ));
        }
    }
    for (character, next) in &mail.next_fake {
        lines.push(format!("mail_next {} {next}", character.get()));
    }
    for (character, ids) in &mail.settled {
        for id in ids {
            lines.push(format!("mail_settled {} {id}", character.get()));
        }
    }
    lines.push(format!("mail_created {}", mail.created));
    lines
}

/// Reads one line of [`state_text`] into `mail`; `None` when it is not one.
pub fn state_of(mail: &mut Mail, line: &str) -> Option<()> {
    let words: Vec<&str> = line.split(' ').collect();
    match words.as_slice() {
        ["mail_note", character, at] => {
            mail.last_note.insert(c(character)?, Tick(n(at)?));
        }
        ["mail_parcel", character, fake, parcel] => {
            mail.parcels
                .entry(c(character)?)
                .or_default()
                .push((n(fake)?, parcel_of(parcel)?));
        }
        ["mail_next", character, next] => {
            mail.next_fake.insert(c(character)?, n(next)?);
        }
        ["mail_settled", character, id] => {
            mail.settled.entry(c(character)?).or_default().insert(n(id)?);
        }
        ["mail_created", created] => mail.created = n(created)?,
        _ => return None,
    }
    Some(())
}
