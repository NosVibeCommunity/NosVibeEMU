//! Mail (D165; `docs/spec/mail/notes.md`, `docs/spec/mail/parcels.md`): the players' notes (`pst` and `post`) and the
//! system's parcels (`pcl` and `parcel`).
//!
//! A note's title and message travel with each space as `0x0B` ([`NoteText`]), both ways.
//!
//! Source: reference servers, the note packet (`pst`: argument, type, id, two unknown numbers, the receiver, the data
//! to the end of the line), the get-gift packet (`pcl`) and the mail packet generators (`post 1`, `post 2`, `post 5`,
//! `parcel 1`, `parcel 2`, `parcel 5`, `parcel 7`).

use std::borrow::Cow;

use proto::{DecodeError, Field, Reader, Rest, Writer};
use proto_derive::Packet;

/// The character a note's text holds instead of a space.
pub const NOTE_SPACE: char = '\u{b}';

/// A note's title or message as one word: written with each space as [`NOTE_SPACE`], read with each [`NOTE_SPACE`]
/// as a space.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteText<'a>(pub Cow<'a, str>);

impl<'a> NoteText<'a> {
    /// The text, with its spaces.
    #[must_use]
    pub fn new(text: &'a str) -> Self {
        Self(Cow::Borrowed(text))
    }

    /// A word as the client wrote it (spaces as [`NOTE_SPACE`]), with its spaces.
    #[must_use]
    pub fn from_wire(word: &'a str) -> Self {
        if word.contains(NOTE_SPACE) {
            Self(Cow::Owned(word.replace(NOTE_SPACE, " ")))
        } else {
            Self(Cow::Borrowed(word))
        }
    }
}

impl<'a> Field<'a> for NoteText<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        let mut buffer = [0; 4];
        for c in self.0.chars() {
            let c = if c == ' ' { NOTE_SPACE } else { c };
            w.push_str(c.encode_utf8(&mut buffer));
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        r.token().map(Self::from_wire)
    }
}

/// `pst <argument> <list> <id> [<unknown> <unknown> <receiver> <title> <message>]`, client to server: send (`1`),
/// delete (`2`) or read (`3`) a note. Only a send carries the rest.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "pst")]
pub struct PostAction<'a> {
    /// `1` send, `2` delete, `3` read.
    pub argument: u8,
    /// `1` the inbox, `2` the outbox.
    pub list: u8,
    /// The note (any number for a send).
    pub id: i64,
    /// A send's rest: two numbers of unknown meaning, the receiver's name, the title and the message.
    #[packet(rest)]
    pub rest: Option<Rest<'a>>,
}

/// A note to send, read from a `pst 1` ([`PostAction::draft`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NoteDraft<'a> {
    /// The receiver's name.
    pub receiver: &'a str,
    /// The title, with its spaces.
    pub title: NoteText<'a>,
    /// The message, with its spaces (empty when the line ends after the title).
    pub message: NoteText<'a>,
}

impl<'a> PostAction<'a> {
    /// The note a `pst 1` sends; `None` when the line has no receiver or no title. A message left out is empty (one
    /// reference reads past the end there and fails); words after the message are part of it (with their spaces).
    #[must_use]
    pub fn draft(&self) -> Option<NoteDraft<'a>> {
        let mut words = self.rest?.0.splitn(5, ' ');
        let _unknown_1 = words.next()?;
        let _unknown_2 = words.next()?;
        let receiver = words.next().filter(|name| !name.is_empty())?;
        let title = words.next().filter(|title| !title.is_empty())?;
        let message = words.next().unwrap_or("");
        Some(NoteDraft {
            receiver,
            title: NoteText::from_wire(title),
            message: NoteText::from_wire(message),
        })
    }
}

/// `pcl <kind> <parcel>`, client to server: claim (`2`) or delete (`5`) a parcel by its number in this session.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "pcl")]
pub struct ParcelAction {
    /// `2` claim, `5` delete.
    pub kind: u8,
    /// The parcel's number in this session.
    pub parcel: u16,
}

/// `post 1 <list> <note> 0 <opened> <yyMMddHHmm> <other> <title>`, server to client: a note in a list.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "post")]
pub struct PostList<'a> {
    /// Always `1`.
    pub kind: u8,
    /// `1` the inbox, `2` the outbox.
    pub list: u8,
    /// The note.
    pub note: u64,
    /// Always `0`.
    pub unknown: u8,
    /// Whether its receiver opened it.
    pub opened: bool,
    /// When it was sent, as `yyMMddHHmm`.
    pub sent: u64,
    /// The other side's name: the sender in the inbox, the receiver in the outbox.
    pub other: &'a str,
    /// The title.
    pub title: NoteText<'a>,
}

/// `post 2 <list> <note>`, server to client: a note left a list.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "post")]
pub struct PostRemoved {
    /// Always `2`.
    pub kind: u8,
    /// `1` the inbox, `2` the outbox.
    pub list: u8,
    /// The note.
    pub note: u64,
}

/// `post 5 <list> <note> 0 0 <class> <gender> -1 0 <hair style> <hair colour> <equipment> <sender> <title> <message>`,
/// server to client: a note opened, with its sender's look when it wrote it.
///
/// Source: reference servers (two of the three write the `0` after `-1`, the third leaves it out; ours follows the
/// two, matching the pinned client: D165).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "post")]
pub struct PostContent<'a> {
    /// Always `5`.
    pub kind: u8,
    /// `1` the inbox, `2` the outbox.
    pub list: u8,
    /// The note.
    pub note: u64,
    /// Always `0`.
    pub unknown_1: u8,
    /// Always `0`.
    pub unknown_2: u8,
    /// The sender's class.
    pub class: u8,
    /// The sender's gender.
    pub gender: u8,
    /// Always `-1`.
    pub unknown_3: i8,
    /// Always `0`.
    pub unknown_4: u8,
    /// The sender's hair style.
    pub hair_style: u8,
    /// The sender's hair colour.
    pub hair_color: u8,
    /// What the sender wore (`<hat>.<armour>.…`, `-1` for an empty slot).
    pub equipment: &'a str,
    /// The sender's name.
    pub sender: &'a str,
    /// The title.
    pub title: NoteText<'a>,
    /// The message.
    pub message: NoteText<'a>,
}

/// `parcel 1 1 <parcel> <gift type> 0 <yyMMddHHmm> <sender> <item> <amount> <pocket>`, server to client: a parcel
/// waits.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "parcel")]
pub struct ParcelList<'a> {
    /// Always `1`.
    pub kind: u8,
    /// Always `1`.
    pub unknown_1: u8,
    /// Its number in this session.
    pub parcel: u16,
    /// `4` normal, `1` the item shop.
    pub gift_type: u8,
    /// Always `0`.
    pub unknown_2: u8,
    /// When it was made, as `yyMMddHHmm`.
    pub created: u64,
    /// Who sent it.
    pub sender: &'a str,
    /// The item.
    pub vnum: u32,
    /// How many.
    pub amount: u16,
    /// The item's pocket (`0` equipment, `1` main, `2` etc, …).
    pub pocket: u8,
}

/// What became of a parcel ([`ParcelResult`]).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ParcelOutcome {
    /// `2`: claimed: the item is in the inventory.
    Claimed = 2,
    /// `5`: not claimed: no room.
    NoSpace = 5,
    /// `7`: deleted.
    Deleted = 7,
}

/// `parcel <outcome> 1 <parcel>`, server to client.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "parcel")]
pub struct ParcelResult {
    /// What became of it.
    pub outcome: ParcelOutcome,
    /// Always `1`.
    pub unknown: u8,
    /// Its number in this session.
    pub parcel: u16,
}

/// A time as the mail packets write it: `yyMMddHHmm` (UTC), from microseconds since the Unix epoch.
#[must_use]
pub fn stamp(micros: i64) -> u64 {
    let minutes = micros.div_euclid(60_000_000);
    let days = minutes.div_euclid(24 * 60);
    let minute_of_day = minutes.rem_euclid(24 * 60);
    // Days to a civil date (proleptic Gregorian), H. Hinnant's algorithm.
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    let value = (year.rem_euclid(100)) * 100_000_000
        + month * 1_000_000
        + day * 10_000
        + (minute_of_day / 60) * 100
        + minute_of_day % 60;
    u64::try_from(value).unwrap_or(0)
}
