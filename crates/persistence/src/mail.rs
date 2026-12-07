//! Mail (D165, migration 0009; `docs/spec/mail/notes.md`, `docs/spec/mail/parcels.md`): the players' notes and the
//! system's parcels, as stored.
//!
//! - A **note** is one row (`mail_notes`) read by both sides: each side deletes it for itself (`deleted_by_sender`,
//!   `deleted_by_receiver`, stored at once so a delete never comes back), and the row goes when both did. The realm's
//!   write-behind sends, reads, opens and deletes notes ([`crate::RealmRepository`]).
//! - A **parcel** is one item held in escrow for its receiver (`mail_parcels`): the item whole (its number, values and
//!   lines), written by a character's save with the realm rows ([`crate::RealmWrite::MailParcelCreate`],
//!   [`crate::RealmWrite::MailParcelClaim`], [`crate::RealmWrite::MailParcelDelete`]), never alone.

use crate::error::RepoError;
use crate::item::{ItemEventKind, ItemLines, ItemValues, NewItemEvent};
use crate::time::Timestamp;
use ids::{CharacterId, ItemInstanceId, ItemVnum, Rarity};
use serde::{Deserialize, Serialize};
use std::fmt;

/// Which list of a character a note is in: the notes it received, or the copies of the notes it sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum NoteBox {
    /// Received (`post` list 1).
    Inbox,
    /// Sent (`post` list 2).
    Outbox,
}

/// The sender's look when it wrote a note: what `post 5` draws.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NoteLook {
    /// The class's code.
    pub class: u8,
    /// The gender's code.
    pub gender: u8,
    /// The hair style's code.
    pub hair_style: u8,
    /// The hair colour's code.
    pub hair_color: u8,
    /// What it wore, as the client's equipment list (`<hat>.<armour>.…`, `-1` for an empty slot).
    pub equipment: String,
}

/// A note to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewNote {
    /// The sender.
    pub sender: CharacterId,
    /// The receiver's name, as typed (found without case among the live characters).
    pub receiver_name: String,
    /// The title (cut by the caller).
    pub title: String,
    /// The message (cut by the caller).
    pub message: String,
    /// The sender's look.
    pub look: NoteLook,
    /// When it is sent.
    pub sent_at: Timestamp,
}

/// The limits a note is sent under (`social.toml` `[notes]`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NoteLimits {
    /// The most notes a character's inbox holds (not deleted by it).
    pub max_inbox: u32,
    /// The most notes a character's outbox holds (not deleted by it).
    pub max_outbox: u32,
    /// Whether a receiver's blacklist stops notes from the characters on it.
    pub block_blacklisted: bool,
}

/// A note as stored, with both names as they are now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredNote {
    /// Its number.
    pub id: u64,
    /// The sender.
    pub sender: CharacterId,
    /// The receiver.
    pub receiver: CharacterId,
    /// The sender's name now.
    pub sender_name: String,
    /// The receiver's name now.
    pub receiver_name: String,
    /// The title.
    pub title: String,
    /// The message.
    pub message: String,
    /// The sender's look when it wrote it.
    pub look: NoteLook,
    /// Whether the receiver opened it.
    pub opened: bool,
    /// When it was sent.
    pub sent_at: Timestamp,
}

/// Why a note was not sent.
#[derive(Debug)]
pub enum SendNoteError {
    /// No live character has the receiver's name.
    NotFound,
    /// The receiver is the sender.
    ToSelf,
    /// The receiver blacklists the sender ([`NoteLimits::block_blacklisted`]).
    Blacklisted,
    /// The receiver's inbox is full.
    InboxFull,
    /// The sender's outbox is full.
    OutboxFull,
    /// The store failed.
    Repo(RepoError),
}

impl From<RepoError> for SendNoteError {
    fn from(error: RepoError) -> Self {
        Self::Repo(error)
    }
}

impl fmt::Display for SendNoteError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotFound => f.write_str("no character has that name"),
            Self::ToSelf => f.write_str("a note to oneself"),
            Self::Blacklisted => f.write_str("the receiver blacklists the sender"),
            Self::InboxFull => f.write_str("the receiver's inbox is full"),
            Self::OutboxFull => f.write_str("the sender's outbox is full"),
            Self::Repo(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for SendNoteError {}

/// The item of a parcel: whole, with its number (D155: an item keeps its number through an escrow).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParcelItem {
    /// Its number.
    pub id: ItemInstanceId,
    /// Its values and lines.
    pub values: ItemValues,
}

/// The `item_snapshot` column: the item's columns of `items` but its place, its lines with their version.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct ItemSnapshot {
    id: u64,
    vnum: u32,
    amount: u16,
    rarity: i8,
    upgrade: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bound_to: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires_at: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lines: Option<ItemLines>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    lines_version: Option<i16>,
}

impl ParcelItem {
    /// The `item_snapshot` column's JSON.
    ///
    /// # Errors
    /// [`RepoError::Unstorable`] when a value does not fit (a number above `i64::MAX`, an empty stack).
    pub fn to_json(&self) -> Result<String, RepoError> {
        let unstorable = |column| RepoError::Unstorable { column };
        if i64::try_from(self.id.get()).is_err() || self.id.get() == 0 {
            return Err(unstorable("mail_parcels.item_id"));
        }
        if self.values.amount == 0 {
            return Err(unstorable("mail_parcels.item_snapshot.amount"));
        }
        let lines = (!self.values.lines.is_empty()).then(|| self.values.lines.clone());
        let snapshot = ItemSnapshot {
            id: self.id.get(),
            vnum: self.values.vnum.get(),
            amount: self.values.amount,
            rarity: self.values.rarity.get(),
            upgrade: self.values.upgrade,
            bound_to: self.values.bound_to.map(CharacterId::get),
            expires_at: self.values.expires_at.map(Timestamp::unix_micros),
            lines_version: lines.as_ref().map(|_| ItemLines::VERSION),
            lines,
        };
        serde_json::to_string(&snapshot).map_err(|_| unstorable("mail_parcels.item_snapshot"))
    }

    /// The item of an `item_snapshot` column.
    ///
    /// # Errors
    /// [`RepoError::Corrupt`] when it does not read (unknown fields, a newer lines version, a bad rarity).
    pub fn from_json(text: &str) -> Result<Self, RepoError> {
        let corrupt = RepoError::Corrupt {
            column: "mail_parcels.item_snapshot",
        };
        let snapshot: ItemSnapshot = serde_json::from_str(text).map_err(|_| RepoError::Corrupt {
            column: "mail_parcels.item_snapshot",
        })?;
        let lines = match (snapshot.lines, snapshot.lines_version) {
            (None, None) => ItemLines::default(),
            (Some(lines), Some(version)) if ItemLines::reads(version) => lines,
            _ => return Err(corrupt),
        };
        if snapshot.amount == 0 || snapshot.id == 0 {
            return Err(corrupt);
        }
        Ok(Self {
            id: ItemInstanceId::new(snapshot.id),
            values: ItemValues {
                vnum: ItemVnum::new(snapshot.vnum),
                amount: snapshot.amount,
                rarity: Rarity::new(snapshot.rarity).ok_or(corrupt)?,
                upgrade: snapshot.upgrade,
                bound_to: snapshot.bound_to.map(CharacterId::new),
                expires_at: snapshot.expires_at.map(Timestamp::from_unix_micros),
                lines,
            },
        })
    }
}

/// A parcel as stored (one not claimed and not deleted, when read for its receiver).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredParcel {
    /// Its number (the `ref` of its `sent` and `received` item events).
    pub id: u64,
    /// The receiver.
    pub receiver: CharacterId,
    /// Who sent it, as shown (a system's name, a game master's).
    pub sender_name: String,
    /// The client's gift type (`4` normal, `1` the item shop).
    pub gift_type: u8,
    /// The item.
    pub item: ParcelItem,
    /// When it was made.
    pub created_at: Timestamp,
}

/// The default gift type of a parcel: normal.
pub const GIFT_NORMAL: u8 = 4;

/// The rules every store keeps for a note to send (before the receiver is found): a title and a message that fit their
/// columns. The caller cut them to the game's limits already.
pub(crate) fn check_note(note: &NewNote) -> Result<(), RepoError> {
    if note.title.chars().count() > 255 {
        return Err(RepoError::Unstorable {
            column: "mail_notes.title",
        });
    }
    if note.message.chars().count() > 1000 {
        return Err(RepoError::Unstorable {
            column: "mail_notes.message",
        });
    }
    Ok(())
}

/// What did it, in the item events of a deleted character's parcels.
pub const DELETED_CHARACTER_SOURCE: &str = "character deleted";

/// The item events a character's deletion logs for each parcel it had not claimed (number, item), in order: the item
/// arrives (`received`, paired with the parcel's `sent`) and is destroyed at once, as a parcel the receiver deletes
/// (`docs/spec/mail/parcels.md`), under the save version `version` the deletion took (order from 0). So the parcel
/// is settled, `audit.realm` stays clean, and nothing stays in an escrow nobody can claim (PR #21 review).
pub(crate) fn deleted_parcel_events(parcels: &[(u64, ParcelItem)], version: u64, at: Timestamp) -> Vec<NewItemEvent> {
    let mut events = Vec::with_capacity(parcels.len() * 2);
    for (seq, (parcel, item)) in (0u32..).step_by(2).zip(parcels) {
        let event = |kind, seq, detail: String| NewItemEvent {
            key: (version, seq),
            at,
            kind,
            item: Some(item.id),
            vnum: item.values.vnum,
            amount: item.values.amount,
            source: DELETED_CHARACTER_SOURCE.to_owned(),
            detail: Some(detail),
        };
        events.push(event(
            ItemEventKind::Received,
            seq,
            format!(
                r#"{{"from":"mail","ref":{parcel},"rarity":{},"upgrade":{}}}"#,
                item.values.rarity.get(),
                item.values.upgrade
            ),
        ));
        events.push(event(
            ItemEventKind::Destroyed,
            seq + 1,
            r#"{"reason":"character deleted"}"#.to_owned(),
        ));
    }
    events
}
