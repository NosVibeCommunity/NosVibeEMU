//! NosBazaar (D167, `docs/spec/bazaar/bazaar.md`): opening it with a NosMerchant Medal (`c_skill`), closing it
//! (`c_close`), searching (`c_blist`, `rc_blist`), listing (`c_reg`, `rc_reg`), one's own listings (`c_slist`,
//! `rc_slist`), buying (`c_buy`, `rc_buy`), claiming (`c_scalc`, `rc_scalc`), changing a price (`c_mod`; its
//! confirmation is the shared `qna`, [`crate::ui::Question`]), and the window (`wopen 32`).
//!
//! Source: reference servers, the bazaar packet handlers and generators (`NosBazaarPacketsExtensions`), the client
//! packets' fields, and the client analysis notes (`c_blist`'s category and vnum lists, `c_close`'s field,
//! `rc_slist`'s two spaces); research notes 3 §B4.

use std::borrow::Cow;

use proto::{DecodeError, DecodeErrorKind, Field, Fields, Packet, Reader, Writer};
use proto_derive::Packet;

use crate::friends::Entries;

/// The `wopen` code of NosBazaar.
pub const BAZAAR_WINDOW: u8 = 32;

/// `c_skill`, client to server: open NosBazaar with a NosMerchant Medal, from anywhere on a general map.
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(header = "c_skill")]
pub struct BazaarSkill;

/// `c_close [<0|1>]`, client to server: NosBazaar's window was closed (the field is ignored).
#[derive(Packet, Clone, Copy, Debug, Default, PartialEq, Eq)]
#[packet(header = "c_close")]
pub struct BazaarClose {
    /// `0` or `1`; meaning unknown (the reference ignores it).
    pub kind: Option<u8>,
}

/// `wopen 32 <medal> <hours>`, server to client: NosBazaar's window, with the medal in force (0 none, 1 silver, 2
/// gold) and the whole hours it has left (`999` without an end, `0` without a medal).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "wopen")]
pub struct BazaarWindow {
    /// Always [`BAZAAR_WINDOW`].
    pub code: u8,
    /// The medal's tier.
    pub medal: u8,
    /// Its hours left.
    pub hours: u16,
}

/// Reads one number of a client line, refusing what is not one (never a panic: the reference's `Convert.ToInt16`
/// throws on a word).
fn number<'a, T: Field<'a>>(r: &mut Reader<'a>, field: &'static str) -> Result<T, DecodeError> {
    T::decode(r).map_err(|e| e.in_field(field))
}

/// `c_blist <page> <category> <sub> <level> <rarity> <upgrade> <order> <n> <category ids…> <m> <vnums…>`, client to
/// server: a search. After the order come the count and codes of the category entries whose name matched the search
/// text (skipped: the server reads the vnums), then the count and items whose name matched (none: `0`, or nothing).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BazaarSearch<'a> {
    /// The page, from 0.
    pub page: u16,
    /// The category (0 all).
    pub category: u8,
    /// The subcategory (0 all).
    pub sub: u8,
    /// The level band (0 all, 1–10 by tens, 11 champion gear, 12–17 champion bands).
    pub level: u8,
    /// The rarity (0 all, else rarity + 1) or a card's perfection band.
    pub rarity: u8,
    /// The upgrade (0 all, else upgrade + 1).
    pub upgrade: u8,
    /// The order: 0 price ascending, 1 price descending, 2 amount ascending, 3 amount descending.
    pub order: u8,
    /// The category entries the name matched (skipped by the server).
    pub categories: Cow<'a, [u16]>,
    /// The items the name matched; none: every item.
    pub vnums: Cow<'a, [u32]>,
}

impl<'a> Fields<'a> for BazaarSearch<'a> {
    fn encode_fields(&self, w: &mut Writer<'_>) {
        self.page.encode(w);
        for value in [
            self.category,
            self.sub,
            self.level,
            self.rarity,
            self.upgrade,
            self.order,
        ] {
            w.separator(b' ');
            value.encode(w);
        }
        w.separator(b' ');
        u16::try_from(self.categories.len()).unwrap_or(u16::MAX).encode(w);
        for code in self.categories.iter() {
            w.separator(b' ');
            code.encode(w);
        }
        w.separator(b' ');
        u16::try_from(self.vnums.len()).unwrap_or(u16::MAX).encode(w);
        for vnum in self.vnums.iter() {
            w.separator(b' ');
            vnum.encode(w);
        }
    }

    fn decode_fields(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let page = number(r, "BazaarSearch.page")?;
        let category = number(r, "BazaarSearch.category")?;
        let sub = number(r, "BazaarSearch.sub")?;
        let level = number(r, "BazaarSearch.level")?;
        let rarity = number(r, "BazaarSearch.rarity")?;
        let upgrade = number(r, "BazaarSearch.upgrade")?;
        let order = number(r, "BazaarSearch.order")?;
        // The lists may be absent (an older client line ends at the order).
        let mut categories = Vec::new();
        if !r.is_at_end() {
            let count: u16 = number(r, "BazaarSearch.categories")?;
            for _ in 0..count {
                categories.push(number(r, "BazaarSearch.categories")?);
            }
        }
        let mut vnums = Vec::new();
        if !r.is_at_end() {
            let count: u16 = number(r, "BazaarSearch.vnums")?;
            for _ in 0..count {
                vnums.push(number(r, "BazaarSearch.vnums")?);
            }
        }
        Ok(Self {
            page,
            category,
            sub,
            level,
            rarity,
            upgrade,
            order,
            categories: Cow::Owned(categories),
            vnums: Cow::Owned(vnums),
        })
    }
}

impl<'a> Packet<'a> for BazaarSearch<'a> {
    const HEADER: &'static str = "c_blist";
}

/// `c_reg <type> <pocket> <slot> <u1> <u2> <duration> <package> <amount> <price> <tax> <medal>`, client to server:
/// list an item. The pocket is the inventory window's code ([`BazaarRegister::pocket_code`]); the duration is the
/// code of the tier's durations (1 the first); the tax is the listing fee the client computed; the medal field is
/// ignored (the server reads its own).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "c_reg")]
pub struct BazaarRegister {
    /// Always `0`.
    pub kind: u8,
    /// The inventory window's pocket code.
    pub pocket: u8,
    /// The slot.
    pub slot: u8,
    /// Unknown.
    pub unknown_3: u8,
    /// Unknown.
    pub unknown_4: u8,
    /// The duration's code.
    pub duration: u8,
    /// Whether it sells only whole.
    pub package: bool,
    /// How many.
    pub amount: u16,
    /// The price of one.
    pub price: u64,
    /// The listing fee the client computed.
    pub tax: u64,
    /// The client's medal state (ignored).
    pub medal: u8,
}

impl BazaarRegister {
    /// The pocket's code (`ids::Pocket::from_code`): the inventory window sends 4 for the equipment pocket and adds 8
    /// to some codes.
    ///
    /// Source: reference servers, the `c_reg` handler (`4` read as `0`, above `7` less `8`).
    #[must_use]
    pub const fn pocket_code(&self) -> u8 {
        match self.pocket {
            4 => 0,
            code if code > 7 => code - 8,
            code => code,
        }
    }
}

/// `rc_reg <1>`, server to client: the item is listed.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "rc_reg")]
pub struct BazaarRegistered {
    /// Always `1`.
    pub ok: u8,
}

/// `c_slist <page> <filter>`, client to server: one's own listings, filtered (0 all, 1 for sale, 2 sold out, 3
/// expired).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "c_slist")]
pub struct BazaarMine {
    /// The page, from 0.
    pub page: u16,
    /// The filter.
    pub filter: u8,
}

/// `c_buy <listing> <vnum> <amount> <price>`, client to server: buy from a listing at the price the client saw.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "c_buy")]
pub struct BazaarBuy {
    /// The listing.
    pub listing: u64,
    /// Its item.
    pub vnum: u32,
    /// How many.
    pub amount: u16,
    /// The price of one, as the client saw it.
    pub price: u64,
}

/// `c_scalc <listing> <vnum> <amount> <max amount> <price>`, client to server: claim a listing (the unsold rest back,
/// the gold of the sold part).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "c_scalc")]
pub struct BazaarClaim {
    /// The listing.
    pub listing: u64,
    /// Its item.
    pub vnum: u32,
    /// How many are left.
    pub amount: u16,
    /// How many were listed.
    pub max_amount: u16,
    /// The price of one.
    pub price: u64,
}

/// `c_mod <listing> <vnum> <amount> <price> <confirmed>`, client to server: change a listing's price; `0` asks the
/// question (with the new listing fee), `1` is the answer (`#c_mod^<listing>^0^0^<price>^1`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "c_mod")]
pub struct BazaarModify {
    /// The listing.
    pub listing: u64,
    /// Its item (`0` in the answer).
    pub vnum: u32,
    /// How many (`0` in the answer).
    pub amount: u16,
    /// The new price of one.
    pub price: u64,
    /// Whether it is the confirmation.
    pub confirmed: u8,
}

/// One listing of `rc_blist`: `<id>|<seller>|<name>|<vnum>|<left>|<package>|<price>|<minutes>|2|0|<rarity>|<upgrade>|
/// <runes>|0|<info>`, the runes empty and the info empty for a plain stack, the info the item's `e_info` without its
/// header, its spaces as `^`.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(sep = '|')]
pub struct SearchEntry<'a> {
    /// The listing.
    pub listing: u64,
    /// The seller.
    pub seller: u64,
    /// The seller's name.
    pub seller_name: &'a str,
    /// The item.
    pub vnum: u32,
    /// How many are left.
    pub left: u16,
    /// Whether it sells only whole.
    pub package: bool,
    /// The price of one.
    pub price: u64,
    /// Minutes until its sale ends.
    pub minutes: i64,
    /// Always `2` (unknown, research 3 Q13).
    pub unknown_8: u8,
    /// Always `0` (unknown).
    pub unknown_9: u8,
    /// The item's rarity.
    pub rarity: i8,
    /// Its upgrade.
    pub upgrade: u8,
    /// Its rune count; empty for a plain stack.
    pub runes: Blank<u8>,
    /// Always `0` (unknown).
    pub unknown_13: u8,
    /// The item's information body.
    pub info: Info<'a>,
}

/// A number or nothing: an empty field of a `|` list.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Blank<T>(pub Option<T>);

impl<'a, T: Field<'a>> Field<'a> for Blank<T> {
    fn encode(&self, w: &mut Writer<'_>) {
        if let Some(value) = &self.0 {
            value.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let token = r.token()?;
        if token.is_empty() {
            return Ok(Self(None));
        }
        let mut one = Reader::nested(token, b'|');
        T::decode(&mut one).map(|value| Self(Some(value)))
    }
}

/// An item's information body (`e_info` without its header, `^` for its spaces), possibly empty: the last field of a
/// listing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Info<'a>(pub Cow<'a, str>);

impl<'a> Field<'a> for Info<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        debug_assert!(!self.0.contains([' ', '|']), "an information body: {:?}", self.0);
        w.push_str(&self.0);
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        Ok(Self(Cow::Borrowed(r.rest().unwrap_or(""))))
    }
}

impl Info<'_> {
    /// The body of an information packet's line (`e_info 0 …` → `0^…`); empty for an empty line.
    #[must_use]
    pub fn of_line(line: &str) -> Info<'static> {
        let body = line.split_once(' ').map_or("", |(_, body)| body);
        Info(Cow::Owned(body.replace(' ', "^")))
    }
}

/// `rc_blist <page>[ <listing>…]`, server to client: a page of a search.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "rc_blist")]
pub struct SearchResult<'a> {
    /// The page.
    pub page: u16,
    /// The listings.
    pub entries: Option<Entries<'a, SearchEntry<'a>>>,
}

/// One listing of `rc_slist`: `<id>|<seller>|<vnum>|<sold>|<amount>|<package>|<price>|<status>|<minutes>|<medal>|0|
/// <rarity>|<upgrade>|<runes>|0|<info>`; the status 1 for sale, 2 sold out, 3 expired; the minutes −1 when not for
/// sale.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(sep = '|')]
pub struct MineEntry<'a> {
    /// The listing.
    pub listing: u64,
    /// The seller.
    pub seller: u64,
    /// The item.
    pub vnum: u32,
    /// How many were sold.
    pub sold: u16,
    /// How many were listed.
    pub amount: u16,
    /// Whether it sells only whole.
    pub package: bool,
    /// The price of one.
    pub price: u64,
    /// Its status.
    pub status: u8,
    /// Minutes until its sale ends; −1 when not for sale.
    pub minutes: i64,
    /// Whether it was listed with a medal.
    pub medal: bool,
    /// Always `0` (unknown, research 3 Q13).
    pub unknown_10: u8,
    /// The item's rarity.
    pub rarity: i8,
    /// Its upgrade.
    pub upgrade: u8,
    /// Its rune count (0 for a plain stack).
    pub runes: u8,
    /// Always `0` (unknown).
    pub unknown_14: u8,
    /// The item's information body.
    pub info: Info<'a>,
}

/// `rc_slist <page>  0[ <listing> ]…`, server to client: a page of one's own listings. The client reads an empty field
/// after the page (two spaces) and each listing followed by a space.
///
/// Source: reference servers, the own listings generator (`rc_slist {index}  0` then ` {entry} ` per listing); the
/// client analysis golden `rc_slist 2  0 70001|…  70000|… `.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MineResult<'a> {
    /// The page.
    pub page: u16,
    /// The listings.
    pub entries: Cow<'a, [MineEntry<'a>]>,
}

impl<'a> Fields<'a> for MineResult<'a> {
    fn encode_fields(&self, w: &mut Writer<'_>) {
        self.page.encode(w);
        w.push_str("  0");
        for entry in self.entries.iter() {
            w.push_str(" ");
            entry.encode(w);
            w.push_str(" ");
        }
    }

    fn decode_fields(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let page = number(r, "MineResult.page")?;
        if r.token()? != "0" {
            return Err(DecodeError::new(DecodeErrorKind::InvalidValue).in_field("MineResult.zero"));
        }
        let mut entries = Vec::new();
        while !r.is_at_end() {
            entries.push(MineEntry::decode(r).map_err(|e| e.in_field("MineResult.entries"))?);
        }
        Ok(Self {
            page,
            entries: Cow::Owned(entries),
        })
    }
}

impl<'a> Packet<'a> for MineResult<'a> {
    const HEADER: &'static str = "rc_slist";
}

/// `rc_buy 1 <vnum> <seller> <amount> <price> 0 <upgrade> <rarity>`, or `rc_buy 0 0  0 0 0 0 0` (refused: an empty
/// seller name), server to client: the answer to `c_buy`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuyResult<'a> {
    /// Bought.
    Bought {
        /// The item.
        vnum: u32,
        /// The seller's name.
        seller: &'a str,
        /// How many.
        amount: u16,
        /// The price of one.
        price: u64,
        /// The item's upgrade.
        upgrade: u8,
        /// Its rarity.
        rarity: i8,
    },
    /// Refused.
    Refused,
}

impl<'a> Fields<'a> for BuyResult<'a> {
    fn encode_fields(&self, w: &mut Writer<'_>) {
        match self {
            Self::Bought {
                vnum,
                seller,
                amount,
                price,
                upgrade,
                rarity,
            } => {
                w.push_str("1 ");
                vnum.encode(w);
                w.separator(b' ');
                seller.encode(w);
                w.separator(b' ');
                amount.encode(w);
                w.separator(b' ');
                price.encode(w);
                w.push_str(" 0 ");
                upgrade.encode(w);
                w.separator(b' ');
                rarity.encode(w);
            }
            Self::Refused => w.push_str("0 0  0 0 0 0 0"),
        }
    }

    fn decode_fields(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        if !bool::decode(r)? {
            return Ok(Self::Refused);
        }
        let vnum = number(r, "BuyResult.vnum")?;
        let seller = r.token()?;
        let amount = number(r, "BuyResult.amount")?;
        let price = number(r, "BuyResult.price")?;
        let _: u8 = number(r, "BuyResult.unknown")?;
        let upgrade = number(r, "BuyResult.upgrade")?;
        let rarity = number(r, "BuyResult.rarity")?;
        Ok(Self::Bought {
            vnum,
            seller,
            amount,
            price,
            upgrade,
            rarity,
        })
    }
}

impl<'a> Packet<'a> for BuyResult<'a> {
    const HEADER: &'static str = "rc_buy";
}

/// `rc_scalc 1 <price> <sold> <amount> <taxes> <profit> <vnum>`, or `rc_scalc 0 -1 -1 -1 -1 -1 ` (refused), server
/// to client: the answer to `c_scalc`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClaimResult {
    /// Claimed.
    Claimed {
        /// The price of one.
        price: u64,
        /// How many were sold.
        sold: u16,
        /// How many were listed.
        amount: u16,
        /// The sale fee taken.
        taxes: u64,
        /// The gold paid out.
        profit: u64,
        /// The item.
        vnum: u32,
    },
    /// Refused.
    Refused,
}

impl Fields<'_> for ClaimResult {
    fn encode_fields(&self, w: &mut Writer<'_>) {
        match self {
            Self::Claimed {
                price,
                sold,
                amount,
                taxes,
                profit,
                vnum,
            } => {
                w.push_str("1 ");
                price.encode(w);
                w.separator(b' ');
                sold.encode(w);
                w.separator(b' ');
                amount.encode(w);
                w.separator(b' ');
                taxes.encode(w);
                w.separator(b' ');
                profit.encode(w);
                w.separator(b' ');
                vnum.encode(w);
            }
            Self::Refused => w.push_str("0 -1 -1 -1 -1 -1 "),
        }
    }

    fn decode_fields(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        if !bool::decode(r)? {
            return Ok(Self::Refused);
        }
        Ok(Self::Claimed {
            price: number(r, "ClaimResult.price")?,
            sold: number(r, "ClaimResult.sold")?,
            amount: number(r, "ClaimResult.amount")?,
            taxes: number(r, "ClaimResult.taxes")?,
            profit: number(r, "ClaimResult.profit")?,
            vnum: number(r, "ClaimResult.vnum")?,
        })
    }
}

impl Packet<'_> for ClaimResult {
    const HEADER: &'static str = "rc_scalc";
}
