//! The family warehouse's window (D164, `docs/spec/families/warehouse.md` §2): its items (`f_stash_all`, `f_stash`)
//! and its history (`fslog_stc`).
//!
//! Source: reference servers, the warehouse packet generators (the item layouts by kind, the removed slot
//! `<slot>.-1.0.0.0`, the history `fslog_stc -1 <0|1>|<name>|<vnum>|<amount>|<hours>…`).

use super::{List, Word};
use proto::{DecodeError, DecodeErrorKind, Field, Reader, Writer};
use proto_derive::Packet;

/// One warehouse slot as the window draws it: `<slot>.<vnum>.<pocket>.<values>`: equipment `<amount>.<rarity>.<upgrade>.<runes>`,
/// a specialist card `<upgrade>.0.0`, anything else `<amount>.0.0.0`; an emptied slot `<slot>.-1.0.0.0`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StashEntry {
    /// The slot.
    pub slot: u16,
    /// The item, `-1` for an emptied slot.
    pub vnum: i64,
    /// The pocket code of its kind (`0` equipment, `1` main, `2` etc, `6` specialist).
    pub pocket: u8,
    /// The values after the pocket (four, or three for a specialist card).
    pub values: Vec<i64>,
}

impl StashEntry {
    /// An emptied slot.
    #[must_use]
    pub fn empty(slot: u16) -> Self {
        Self {
            slot,
            vnum: -1,
            pocket: 0,
            values: vec![0, 0],
        }
    }
}

impl Field<'_> for StashEntry {
    fn encode(&self, w: &mut Writer<'_>) {
        self.slot.encode(w);
        w.separator(b'.');
        self.vnum.encode(w);
        w.separator(b'.');
        self.pocket.encode(w);
        for value in &self.values {
            w.separator(b'.');
            value.encode(w);
        }
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let invalid = || DecodeError::new(DecodeErrorKind::InvalidValue);
        let token = r.token()?;
        let mut parts = token.split('.');
        let slot = parts.next().and_then(|v| v.parse().ok()).ok_or_else(invalid)?;
        let vnum = parts.next().and_then(|v| v.parse().ok()).ok_or_else(invalid)?;
        let pocket = parts.next().and_then(|v| v.parse().ok()).ok_or_else(invalid)?;
        let values = parts
            .map(|v| v.parse().map_err(|_| invalid()))
            .collect::<Result<Vec<i64>, _>>()?;
        Ok(Self {
            slot,
            vnum,
            pocket,
            values,
        })
    }
}

/// `f_stash_all <capacity> <slot>…`: the warehouse window opens with every item.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "f_stash_all")]
pub struct StashAll {
    /// Its slots.
    pub capacity: u16,
    /// The items.
    pub items: Option<List<StashEntry>>,
}

/// `f_stash <slot>`: one slot changed.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "f_stash")]
pub struct StashSlotChanged {
    /// The slot as it is now.
    pub entry: StashEntry,
}

/// One entry of `fslog_stc`: `<0 put|1 withdrawn>|<name>|<vnum>|<amount>|<hours ago>`.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(sep = '|')]
pub struct StashLogEntry {
    /// `1` withdrawn, `0` put.
    pub withdraw: bool,
    /// Who.
    pub name: Word,
    /// The item.
    pub vnum: u32,
    /// How many.
    pub amount: u32,
    /// Hours ago, rounded down.
    pub hours: u64,
}

/// `fslog_stc -1 <entry>…`: the warehouse history, newest first.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "fslog_stc")]
pub struct StashHistory {
    /// Always `-1`.
    pub kind: i8,
    /// The entries.
    pub entries: Option<List<StashLogEntry>>,
}
