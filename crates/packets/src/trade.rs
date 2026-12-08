//! Trade (player-to-player exchange, D166; `docs/spec/trade/exchange.md`): the client's requests (`req_exc`, its
//! offer `exc_list`), the trade window the server draws (`exc_list 1 ...`), its end (`exc_close`) and the bank line
//! sent with an opening window (`gbex`).
//!
//! `exc_list` travels both ways with different layouts: the client sends its offer (gold, bank gold, item triplets),
//! the server draws the window with the other side's offer.

use std::borrow::Cow;

use ids::ItemVnum;
use proto::{DecodeError, DecodeErrorKind, Field, Reader, Writer};
use proto_derive::Packet;

/// The most items one side puts into a trade.
///
/// Source: reference server, the `exc_list` handler (it reads at most 10 triplets); the client's window has 10 slots.
pub const MAX_OFFERED: usize = 10;

/// The first field of every `exc_list` the server sends: the window.
///
/// Source: reference server, the exchange window generators (`exc_list 1 ...`).
pub const EXCHANGE_WINDOW: u8 = 1;

/// What a `req_exc` asks, by the client's code.
///
/// Source: reference server, the exchange request type enumeration (identical in every reference; `0` is unknown and
/// never sent).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ExchangeRequestKind {
    /// `1`: asks the target to trade (the player's context menu).
    Requested = 1,
    /// `2`: accepts the target's invitation (the dialog's Yes).
    Accepted = 2,
    /// `3`: confirms the trade as both offers stand (sent bare).
    Confirmed = 3,
    /// `4`: cancels the trade (sent bare).
    Cancelled = 4,
    /// `5`: declines the target's invitation (the dialog's No).
    Declined = 5,
}

/// `req_exc <type> [<character>]`, client to server: a trade request about another character. The client sends the
/// confirmation (`3`) and the cancellation (`4`) without a character.
///
/// Source: reference server, the exchange request packet; the client binary's analysis (`req_exc 3` and `req_exc 4`
/// are sent bare).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "req_exc")]
pub struct ExchangeRequest {
    /// What it asks.
    pub kind: ExchangeRequestKind,
    /// The character it is about, when it names one.
    pub target: Option<u64>,
}

/// One item of a client's offer: where it is and how many of it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct OfferedItem {
    /// The pocket's code (the client sends 0 equipment, 1 main, 2 etc).
    pub pocket: u8,
    /// The slot.
    pub slot: u8,
    /// How many.
    pub amount: u16,
}

/// The items of a client's offer: `<pocket> <slot> <amount>` each, separated by spaces, at most [`MAX_OFFERED`]. A
/// line with more, or with a triplet cut short, is refused.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct OfferedItems<'a>(pub Cow<'a, [OfferedItem]>);

impl<'a> Field<'a> for OfferedItems<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, item) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            item.pocket.encode(w);
            w.separator(b' ');
            item.slot.encode(w);
            w.separator(b' ');
            item.amount.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let mut items = Vec::new();
        while r.peek().is_some() {
            if items.len() == MAX_OFFERED {
                return Err(DecodeError::new(DecodeErrorKind::InvalidValue));
            }
            items.push(OfferedItem {
                pocket: u8::decode(r)?,
                slot: u8::decode(r)?,
                amount: u16::decode(r)?,
            });
        }
        Ok(Self(Cow::Owned(items)))
    }
}

/// `exc_list <gold> <bank gold> [<pocket> <slot> <amount>]...`, client to server: the player's offer, sent once.
/// Gold and bank gold are read signed, so a negative offer reaches the rules (which refuse it).
///
/// Source: reference server, the `exc_list` handler (the line split by hand: gold, bank gold in thousands, then up to
/// 10 triplets); the client binary's analysis (`"exc_list " + gold + " " + bank gold + <items>`).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "exc_list")]
pub struct ExchangeList<'a> {
    /// The gold offered.
    pub gold: i64,
    /// The bank gold offered, in thousands.
    pub bank_gold: i64,
    /// The items offered, in the window's order (`None` for none).
    pub items: Option<OfferedItems<'a>>,
}

impl ExchangeList<'_> {
    /// The items offered, in the window's order.
    #[must_use]
    pub fn items(&self) -> &[OfferedItem] {
        self.items.as_ref().map_or(&[], |items| &items.0)
    }
}

/// `exc_list 1 <character> -1`, server to client: an empty trade window with `partner`, opened on both sides when an
/// invitation is accepted.
///
/// Source: reference server, the empty exchange window generator.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "exc_list")]
pub struct ExchangeWindowEmpty {
    /// [`EXCHANGE_WINDOW`].
    pub mode: u8,
    /// The other player.
    pub partner: u64,
    /// `-1`: nothing offered.
    pub empty: i8,
}

impl ExchangeWindowEmpty {
    /// The empty window of a trade with `partner`.
    #[must_use]
    pub const fn new(partner: u64) -> Self {
        Self {
            mode: EXCHANGE_WINDOW,
            partner,
            empty: -1,
        }
    }
}

/// One item of an offer as the window shows it, by its index in the offer.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ExchangeEntry {
    /// Equipment (pocket 0): `<index>.0.<vnum>.<rarity>.<upgrade>.<runes>`.
    Equipment {
        /// Its index in the offer.
        index: u8,
        /// Its definition.
        vnum: ItemVnum,
        /// Its rarity.
        rarity: i8,
        /// Its upgrade.
        upgrade: u8,
        /// How many rune lines it carries.
        runes: u8,
    },
    /// A stack (main or etc): `<index>.<pocket>.<vnum>.<amount>.0`.
    Stack {
        /// Its index in the offer.
        index: u8,
        /// Its pocket's code.
        pocket: u8,
        /// Its definition.
        vnum: ItemVnum,
        /// How many.
        amount: u16,
    },
}

impl<'a> Field<'a> for ExchangeEntry {
    fn encode(&self, w: &mut Writer<'_>) {
        match *self {
            Self::Equipment {
                index,
                vnum,
                rarity,
                upgrade,
                runes,
            } => {
                w.push_u64(u64::from(index));
                w.push_str(".0.");
                w.push_u64(u64::from(vnum.get()));
                w.separator(b'.');
                w.push_i64(i64::from(rarity));
                w.separator(b'.');
                w.push_u64(u64::from(upgrade));
                w.separator(b'.');
                w.push_u64(u64::from(runes));
            }
            Self::Stack {
                index,
                pocket,
                vnum,
                amount,
            } => {
                w.push_u64(u64::from(index));
                w.separator(b'.');
                w.push_u64(u64::from(pocket));
                w.separator(b'.');
                w.push_u64(u64::from(vnum.get()));
                w.separator(b'.');
                w.push_u64(u64::from(amount));
                w.push_str(".0");
            }
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let invalid = DecodeError::new(DecodeErrorKind::InvalidValue);
        let mut parts = Reader::nested(r.token()?, b'.');
        let index = u8::decode(&mut parts)?;
        let pocket = u8::decode(&mut parts)?;
        let vnum = ItemVnum::new(u32::decode(&mut parts)?);
        let entry = if pocket == 0 {
            Self::Equipment {
                index,
                vnum,
                rarity: i8::decode(&mut parts)?,
                upgrade: u8::decode(&mut parts)?,
                runes: u8::decode(&mut parts)?,
            }
        } else {
            let amount = u16::decode(&mut parts)?;
            if u8::decode(&mut parts)? != 0 {
                return Err(invalid);
            }
            Self::Stack {
                index,
                pocket,
                vnum,
                amount,
            }
        };
        parts.finish()?;
        Ok(entry)
    }
}

/// The items of a window: each entry separated by one space (fixing a reference server that leaves the space out
/// after an equipment entry, so two entries run together), `-1` for none.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ExchangeEntries<'a>(pub Cow<'a, [ExchangeEntry]>);

impl<'a> Field<'a> for ExchangeEntries<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        if self.0.is_empty() {
            w.push_str("-1");
            return;
        }
        for (index, entry) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            entry.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        if r.peek() == Some("-1") {
            r.token()?;
            return Ok(Self::default());
        }
        let mut entries = Vec::new();
        while r.peek().is_some() {
            if entries.len() == MAX_OFFERED {
                return Err(DecodeError::new(DecodeErrorKind::InvalidValue));
            }
            entries.push(ExchangeEntry::decode(r)?);
        }
        if entries.is_empty() {
            return Err(DecodeError::new(DecodeErrorKind::InvalidValue));
        }
        Ok(Self(Cow::Owned(entries)))
    }
}

/// `exc_list 1 <character> <gold> <bank gold> <items or -1>`, server to client: the offer `registrant` registered, to
/// the other side of the trade.
///
/// Source: reference server, the exchange window generator (gold, bank gold in thousands, the entries or `-1`).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "exc_list")]
pub struct ExchangeWindow<'a> {
    /// [`EXCHANGE_WINDOW`].
    pub mode: u8,
    /// Who registered the offer.
    pub registrant: u64,
    /// The gold offered.
    pub gold: u64,
    /// The bank gold offered, in thousands (always 0 until a bank exists).
    pub bank_gold: u64,
    /// The items offered.
    pub items: ExchangeEntries<'a>,
}

/// How a trade ended, by the client's code.
///
/// Source: reference server, the exchange close type enumeration.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum ExchangeOutcome {
    /// `0`: cancelled or failed.
    Cancelled = 0,
    /// `1`: done.
    Completed = 1,
}

/// `exc_close <0|1>`, server to client: the trade window closes, cancelled (`0`) or done (`1`); sent to both sides.
///
/// Source: reference server, the exchange close packet.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "exc_close")]
pub struct ExchangeClose {
    /// How it ended.
    pub outcome: ExchangeOutcome,
}

/// `gbex <bank gold in thousands> <gold> <bank rank> <bank penalty>`, server to client: the bank's numbers for the
/// trade window's bank-gold field, sent with an opening window. Without a bank, `gbex 0 <gold> 0 0`.
///
/// Source: reference server, the `gbex` generator, sent to both sides when the window opens.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "gbex")]
pub struct BankExchangeInfo {
    /// The bank's gold, in thousands.
    pub bank_gold: u64,
    /// The gold carried.
    pub gold: u64,
    /// The bank rank.
    pub rank: u8,
    /// The bank penalty, in gold.
    pub penalty: u64,
}
