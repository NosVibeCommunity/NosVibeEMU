//! The inventory's pockets as the client lists them: `inv` (a whole pocket), `ivn` (one slot) and `exts` (the
//! pockets' sizes).
//!
//! Sources: reference server, the startup inventory (`inv` per pocket, in the order equipment, main, etc, miniland,
//! specialist, costume), the inventory add and remove packets (`ivn`), the inventory extensions packet (`exts`).

use std::borrow::Cow;

use ids::{ItemVnum, Pocket};
use proto::{DecodeError, DecodeErrorKind, Field, Fields, Packet, Reader, Writer};
use proto_derive::Packet;

/// One slot of a pocket, as `inv` and `ivn` write it. Its form follows the pocket (the client reads each pocket's
/// entries its own way), so it is read with [`PocketEntry::decode_in`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PocketEntry {
    /// The equipment pocket: `<slot>.<item>.<rarity>.<upgrade>.<extra>[.<runes>]`.
    Gear {
        /// The slot.
        slot: u8,
        /// The item.
        item: ItemVnum,
        /// Its rarity.
        rarity: i8,
        /// Its upgrade (a dyeable item's design in the reference server, which we do not keep yet).
        upgrade: u16,
        /// A specialist card's stone upgrade; on `ivn`, `1` for a bound item of sub-type 7; else `0`.
        extra: u8,
        /// The carved rune level: on every `ivn` line, and on `inv` lines of what is not a specialist card.
        runes: Option<u8>,
    },
    /// The main and etc pockets: `<slot>.<item>.<amount>.0`.
    Stack {
        /// The slot.
        slot: u8,
        /// The item.
        item: ItemVnum,
        /// How many.
        amount: u16,
    },
    /// The miniland pocket: `<slot>.<item>.<amount>`.
    Miniland {
        /// The slot.
        slot: u8,
        /// The item.
        item: ItemVnum,
        /// How many.
        amount: u16,
    },
    /// The specialist and costume pockets: `<slot>.<item>.<rarity>.<upgrade>.<extra>`.
    Card {
        /// The slot.
        slot: u8,
        /// The item.
        item: ItemVnum,
        /// Its rarity.
        rarity: i8,
        /// Its upgrade.
        upgrade: u8,
        /// A specialist card's stone upgrade, `0` in the costume pocket.
        extra: u8,
    },
    /// An emptied slot (`ivn` only): `<slot>.0.0.0.0`. The client empties an equipment, specialist or costume slot
    /// on item `0` and a main or etc slot on amount `0`, so this one form empties any pocket's slot.
    Empty {
        /// The slot.
        slot: u8,
    },
}

impl PocketEntry {
    /// The slot it is about.
    #[must_use]
    pub const fn slot(&self) -> u8 {
        match *self {
            Self::Gear { slot, .. }
            | Self::Stack { slot, .. }
            | Self::Miniland { slot, .. }
            | Self::Card { slot, .. }
            | Self::Empty { slot } => slot,
        }
    }

    /// Writes the entry (one field).
    pub fn encode(&self, w: &mut Writer<'_>) {
        let dot = |w: &mut Writer<'_>| w.separator(b'.');
        match *self {
            Self::Gear {
                slot,
                item,
                rarity,
                upgrade,
                extra,
                runes,
            } => {
                slot.encode(w);
                dot(w);
                item.get().encode(w);
                dot(w);
                rarity.encode(w);
                dot(w);
                upgrade.encode(w);
                dot(w);
                extra.encode(w);
                if let Some(runes) = runes {
                    dot(w);
                    runes.encode(w);
                }
            }
            Self::Stack { slot, item, amount } => {
                slot.encode(w);
                dot(w);
                item.get().encode(w);
                dot(w);
                amount.encode(w);
                w.push_str(".0");
            }
            Self::Miniland { slot, item, amount } => {
                slot.encode(w);
                dot(w);
                item.get().encode(w);
                dot(w);
                amount.encode(w);
            }
            Self::Card {
                slot,
                item,
                rarity,
                upgrade,
                extra,
            } => {
                slot.encode(w);
                dot(w);
                item.get().encode(w);
                dot(w);
                rarity.encode(w);
                dot(w);
                upgrade.encode(w);
                dot(w);
                extra.encode(w);
            }
            Self::Empty { slot } => {
                slot.encode(w);
                w.push_str(".0.0.0.0");
            }
        }
    }

    /// Reads one entry of a slot of `pocket` (one field).
    ///
    /// # Errors
    /// [`DecodeError`] when the field is not an entry of that pocket's form, nor the emptied form.
    pub fn decode_in(pocket: Pocket, r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        let token = r.token()?;
        let mut parts = Reader::nested(token, b'.');
        let slot = u8::decode(&mut parts)?;
        if is_empty_form(token) {
            return Ok(Self::Empty { slot });
        }
        let item = ItemVnum::new(u32::decode(&mut parts)?);
        let entry = match pocket {
            Pocket::Equipment => {
                let rarity = i8::decode(&mut parts)?;
                let upgrade = u16::decode(&mut parts)?;
                let extra = u8::decode(&mut parts)?;
                let runes = if parts.is_at_end() {
                    None
                } else {
                    Some(u8::decode(&mut parts)?)
                };
                Self::Gear {
                    slot,
                    item,
                    rarity,
                    upgrade,
                    extra,
                    runes,
                }
            }
            Pocket::Main | Pocket::Etc => {
                let amount = u16::decode(&mut parts)?;
                if parts.token()? != "0" {
                    return Err(DecodeError::new(DecodeErrorKind::InvalidValue));
                }
                Self::Stack { slot, item, amount }
            }
            Pocket::Miniland => Self::Miniland {
                slot,
                item,
                amount: u16::decode(&mut parts)?,
            },
            Pocket::Specialist | Pocket::Costume => Self::Card {
                slot,
                item,
                rarity: i8::decode(&mut parts)?,
                upgrade: u8::decode(&mut parts)?,
                extra: u8::decode(&mut parts)?,
            },
        };
        parts.finish()?;
        Ok(entry)
    }
}

/// Whether a field is `<slot>.0.0.0.0`.
fn is_empty_form(token: &str) -> bool {
    token
        .split_once('.')
        .is_some_and(|(slot, rest)| !slot.is_empty() && slot.bytes().all(|b| b.is_ascii_digit()) && rest == "0.0.0.0")
}

/// Reads a pocket's code.
fn pocket(r: &mut Reader<'_>) -> Result<Pocket, DecodeError> {
    Pocket::from_code(u8::decode(r)?).ok_or(DecodeError::new(DecodeErrorKind::InvalidValue))
}

/// `inv`, server to client: every item of one pocket, by slot. An empty pocket is `inv <pocket>` alone.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PocketList<'a> {
    /// The pocket.
    pub pocket: Pocket,
    /// Its items, each in the pocket's form.
    pub items: Cow<'a, [PocketEntry]>,
}

impl<'a> Fields<'a> for PocketList<'a> {
    fn encode_fields(&self, w: &mut Writer<'_>) {
        self.pocket.code().encode(w);
        for entry in self.items.iter() {
            w.separator(b' ');
            entry.encode(w);
        }
    }

    fn decode_fields(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let pocket = pocket(r).map_err(|e| e.in_field("PocketList.pocket"))?;
        let mut items = Vec::new();
        while !r.is_at_end() {
            items.push(PocketEntry::decode_in(pocket, r).map_err(|e| e.in_field("PocketList.items"))?);
        }
        Ok(Self {
            pocket,
            items: Cow::Owned(items),
        })
    }
}

impl<'a> Packet<'a> for PocketList<'a> {
    const HEADER: &'static str = "inv";
}

/// `ivn`, server to client: one slot of a pocket changed (an item put there or changed) or was emptied.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PocketSlot {
    /// The pocket.
    pub pocket: Pocket,
    /// The slot as it is now.
    pub entry: PocketEntry,
}

impl<'a> Fields<'a> for PocketSlot {
    fn encode_fields(&self, w: &mut Writer<'_>) {
        self.pocket.code().encode(w);
        w.separator(b' ');
        self.entry.encode(w);
    }

    fn decode_fields(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let pocket = pocket(r).map_err(|e| e.in_field("PocketSlot.pocket"))?;
        let entry = PocketEntry::decode_in(pocket, r).map_err(|e| e.in_field("PocketSlot.entry"))?;
        Ok(Self { pocket, entry })
    }
}

impl Packet<'_> for PocketSlot {
    const HEADER: &'static str = "ivn";
}

/// `exts`, server to client: how many slots the equipment, main and etc pockets have, and the raid pocket's.
///
/// Source: reference server, inventory extensions packet (`exts 0 <equipment> <main> <etc> <raid>`; its raid pocket
/// size is `0`, it has none).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "exts")]
pub struct PocketSizes {
    /// Always `0`; meaning unknown.
    pub unknown_0: u8,
    /// The equipment pocket's slots.
    pub equipment: u16,
    /// The main pocket's slots.
    pub main: u16,
    /// The etc pocket's slots.
    pub etc: u16,
    /// The raid pocket's slots (`0`: none).
    pub raid: u16,
}
