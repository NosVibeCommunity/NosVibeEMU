//! NPC shops and crafting (task 7.4, `docs/spec/shops/shops.md` and `crafting.md`): the client's `shopping`, `buy`,
//! `sell` and `pdtse`; the server's listing (`n_inv`), its notes (`s_memo`), the reputation line (`fd`), the recipe
//! lists (`m_list`), a crafted item (`pdti`), a closed window (`shop_end`), a sound (`guri 19`) and an item's window
//! (`wopen <code> <slot> 0`).
//!
//! Sources: reference server, the packets of the same headers and their generators (named on each); the client's
//! reader of each server packet (the reference's packet dump of the client: how many fields it reads).

use std::borrow::Cow;

use crate::chat::ChatText;
use crate::entity::EntityRef;
use crate::monsters::NpcTag;
use proto::{DecodeError, DecodeErrorKind, Field, Reader, Writer};
use proto_derive::Packet;

/// `shopping <tab> <unknown> <entity kind> <npc>`, client to server: a dialog's shop button (`shopping <tab> 0 2
/// <npc>`).
///
/// Source: reference server, the `shopping` packet (type at 0, the NPC at 3); the client's sender (`shopping <tab> 0
/// {kind} {id}`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "shopping")]
pub struct ShopRequest {
    /// The tab the button opens.
    pub tab: u8,
    /// Always `0`.
    pub unknown_1: u8,
    /// The entity kind (`2` an NPC).
    pub entity_kind: u8,
    /// The NPC's client ID.
    pub npc: i64,
}

/// `buy <kind> <owner> <slot> <amount>`, client to server: buy a row of a shop (`buy 2 <npc> <slot> <amount>`), or
/// learn a skill (`buy 2 <npc> <skill> <amount>`, the amount `1` once a replacement was confirmed); `1` a player's
/// shop (Phase 8).
///
/// Source: reference server, the `buy` packet (type, owner, slot, amount).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "buy")]
pub struct Buy {
    /// `2` an NPC's shop; `1` a player's.
    pub kind: u8,
    /// The NPC's client ID (the character for a player's shop).
    pub owner: i64,
    /// The row's slot, or the skill's number.
    pub slot: i32,
    /// How many.
    pub amount: i32,
}

impl Buy {
    /// The kind of an NPC's shop.
    pub const NPC_SHOP: u8 = 2;
}

/// `sell <entity kind> <npc> <data> [<slot> <amount>]`, client to server: sell an item (`data` its pocket, with the
/// slot and the amount), or a skill (`data` the skill, without them).
///
/// Source: reference server, the `sell` packet (data at 2, slot at 3, amount at 4: both present for an item); the
/// client's sender (`sell {kind} {id}…`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "sell")]
pub struct Sell {
    /// The entity kind (`2` an NPC).
    pub entity_kind: u8,
    /// The NPC's client ID.
    pub npc: i64,
    /// The pocket of the item, or the skill.
    pub data: i32,
    /// The item's slot.
    pub slot: Option<i32>,
    /// How many.
    pub amount: Option<i32>,
}

/// `pdtse <kind> <item> [<unknown> [<equipment slot> [<option>]]]`, client to server: in a crafting list, ask for a
/// recipe's materials (`kind` 1) or make it (`kind` 0).
///
/// Source: reference server, the `pdtse` packet and its handler (type 1: the materials, else craft).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "pdtse")]
pub struct CraftRequest {
    /// `1` the materials; `0` make it.
    pub kind: u8,
    /// The item the recipe makes.
    pub item: i32,
    /// Unknown.
    pub unknown_2: Option<i32>,
    /// An equipment slot (a heroic recipe that keeps a shell: not built, `docs/spec/shops/crafting.md`).
    pub equipment_slot: Option<i32>,
    /// An option (2: the shell is not kept).
    pub option: Option<i32>,
}

impl CraftRequest {
    /// The kind that asks for the materials.
    pub const MATERIALS: u8 = 1;
}

/// One item row of `n_inv`.
///
/// Source: reference server, the listing's two entry forms: equipment (inventory type 0) `<type>.<slot>.<item>.
/// <rarity>.<upgrade or design>.<price>.0.0`, every other pocket `<type>.<slot>.<item>.-1.<price>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShopRow {
    /// An item of the equipment pocket.
    Gear {
        /// The listing slot.
        slot: u16,
        /// The item.
        item: u32,
        /// The rarity it is sold with.
        rarity: i8,
        /// Its upgrade, or a dyeable item's design.
        upgrade: u8,
        /// The price shown (tax included; reputation for an item priced in it).
        price: u64,
    },
    /// An item of another pocket.
    Stack {
        /// The pocket's code.
        pocket: u8,
        /// The listing slot.
        slot: u16,
        /// The item.
        item: u32,
        /// The price shown.
        price: u64,
    },
}

impl ShopRow {
    fn encode(&self, w: &mut Writer<'_>) {
        match *self {
            Self::Gear {
                slot,
                item,
                rarity,
                upgrade,
                price,
            } => {
                0u8.encode(w);
                for value in [i64::from(slot), i64::from(item), i64::from(rarity), i64::from(upgrade)] {
                    w.separator(b'.');
                    value.encode(w);
                }
                w.separator(b'.');
                price.encode(w);
                w.push_str(".0.0");
            }
            Self::Stack {
                pocket,
                slot,
                item,
                price,
            } => {
                pocket.encode(w);
                w.separator(b'.');
                slot.encode(w);
                w.separator(b'.');
                item.encode(w);
                w.push_str(".-1.");
                price.encode(w);
            }
        }
    }

    fn decode(token: &str) -> Result<Self, DecodeError> {
        let invalid = || DecodeError::new(DecodeErrorKind::InvalidValue);
        let mut parts = Reader::nested(token, b'.');
        let pocket = u8::decode(&mut parts)?;
        let slot = u16::decode(&mut parts)?;
        let item = u32::decode(&mut parts)?;
        if pocket == 0 {
            let rarity = i8::decode(&mut parts)?;
            let upgrade = u8::decode(&mut parts)?;
            let price = u64::decode(&mut parts)?;
            if i32::decode(&mut parts)? != 0 || i32::decode(&mut parts)? != 0 || !parts.is_at_end() {
                return Err(invalid());
            }
            return Ok(Self::Gear {
                slot,
                item,
                rarity,
                upgrade,
                price,
            });
        }
        if i32::decode(&mut parts)? != -1 {
            return Err(invalid());
        }
        let price = u64::decode(&mut parts)?;
        parts
            .is_at_end()
            .then_some(Self::Stack {
                pocket,
                slot,
                item,
                price,
            })
            .ok_or_else(invalid)
    }
}

/// The rows of an item shop's `n_inv`, each its own field.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ShopRows<'a>(pub Cow<'a, [ShopRow]>);

impl<'a> Field<'a> for ShopRows<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, row) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            row.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let mut rows = Vec::new();
        while !r.is_at_end() {
            rows.push(ShopRow::decode(r.token()?)?);
        }
        Ok(Self(Cow::Owned(rows)))
    }
}

/// `n_inv 2 <npc> 0 <tax> [<rows>]`, server to client: an item shop's tab, with the tax percent the prices include
/// (100 none).
///
/// Source: reference server, the NPC shop item listing (visual type 2, the NPC, `0`, the shop type: 100, 110, 120 or
/// 150 by dignity; the rows; none: the line ends after the shop type); the client reads the tab's rows after field 3.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "n_inv")]
pub struct ShopItems<'a> {
    /// `2`.
    pub kind: NpcTag,
    /// The NPC's client ID.
    pub npc: u32,
    /// Always `0`.
    pub unknown_2: u8,
    /// The tax percent of the prices (100: none).
    pub tax: u16,
    /// The rows of the tab.
    #[packet(rest)]
    pub rows: Option<ShopRows<'a>>,
}

/// Numbers in a row, each its own field.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NumberList<'a>(pub Cow<'a, [i32]>);

impl<'a> Field<'a> for NumberList<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, number) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            number.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let mut numbers = Vec::new();
        while !r.is_at_end() {
            numbers.push(i32::decode(r)?);
        }
        Ok(Self(Cow::Owned(numbers)))
    }
}

/// `n_inv 2 <npc> 0 <class tab> [<skills>]`, server to client: a skill shop's tab: `<class tab>` `1` when the tab is a
/// class's (its skills of the player's class only), else `0`.
///
/// Source: reference server, the NPC shop skill listing (visual type 2, the NPC, `0`, the shop type: 1 once a row of a
/// class tab was read; the skills; none: the line ends after the shop type).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "n_inv")]
pub struct ShopSkills<'a> {
    /// `2`.
    pub kind: NpcTag,
    /// The NPC's client ID.
    pub npc: u32,
    /// Always `0`.
    pub unknown_2: u8,
    /// `1` for a class's tab.
    pub class_tab: u8,
    /// The skills.
    #[packet(rest)]
    pub skills: Option<NumberList<'a>>,
}

/// The kinds of `s_memo`. Source: reference server, its memo type enum.
pub mod memo_kind {
    /// A purchase or a sale done.
    pub const BALANCE: u8 = 1;
    /// A refusal.
    pub const ERROR: u8 = 3;
}

/// `s_memo <kind> <text>`, server to client: a line in the shop window's log.
///
/// Source: reference server, the memo packet (type, message) and the shop handlers' notes; the client reads the text
/// as the rest of the line.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "s_memo")]
pub struct ShopMemo<'a> {
    /// [`memo_kind`].
    pub kind: u8,
    /// The text.
    pub message: ChatText<'a>,
}

/// `fd <reputation> <reputation icon> <dignity> <dignity icon>`, server to client: the reputation and dignity, after
/// either changed.
///
/// Source: reference server, the `fd` packet and its generator (reputation, its icon, dignity as a whole number, the
/// dignity icon).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "fd")]
pub struct Reputation {
    /// The reputation.
    pub reputation: i64,
    /// Its icon (its rank).
    pub reputation_icon: u8,
    /// The dignity.
    pub dignity: i32,
    /// Its icon (1 to 6).
    pub dignity_icon: u8,
}

/// `m_list 2 [<items>…]`, server to client: a crafting list: the items its recipes make, then `-100` for an NPC's list
/// (a producer item's has no mark).
///
/// Source: reference server, the recipe list packets (`m_list 2`, the produced items, the trailing `-100` for an NPC;
/// none for an item whose list is empty); the client compares field 1 against `-100` and its kin.
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "m_list")]
pub struct RecipeList<'a> {
    /// `2`.
    pub kind: u8,
    /// The items, then the mark.
    #[packet(rest)]
    pub items: Option<NumberList<'a>>,
}

impl RecipeList<'_> {
    /// The kind of a recipe list.
    pub const KIND: u8 = 2;
    /// The mark that ends an NPC's list.
    pub const NPC_MARK: i32 = -100;
}

/// `m_list 3 <amount> [<item> <amount>]… -1`, server to client: a recipe's materials (`m_list 3 0 -1` when none
/// matches).
///
/// Source: reference server, the recipe materials packet (`m_list 3`, the amount made, each material and its amount,
/// `-1`; the empty answer `m_list 3 0 -1`).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "m_list")]
pub struct RecipeMaterials<'a> {
    /// `3`.
    pub kind: u8,
    /// How many the recipe makes.
    pub amount: u16,
    /// Each material and its amount, then `-1`.
    #[packet(rest)]
    pub materials: NumberList<'a>,
}

impl RecipeMaterials<'_> {
    /// The kind of a recipe's materials.
    pub const KIND: u8 = 3;
}

/// `pdti <kind> <item> <amount> <slot> <upgrade> <rarity>`, server to client: an item made (`kind` 11: crafted).
///
/// Source: reference server, the `pdti` packet (type, vnum, amount, slot, upgrade, rarity) and the crafting handler
/// (type "item has been produced", 11); the client reads four fields and two optional ones.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "pdti")]
pub struct Produced {
    /// `11`: crafted.
    pub kind: u8,
    /// The item.
    pub item: u32,
    /// How many.
    pub amount: u16,
    /// Its slot in its pocket.
    pub slot: u8,
    /// Its upgrade.
    pub upgrade: u8,
    /// Its rarity.
    pub rarity: i8,
}

impl Produced {
    /// The kind of a crafted item. Source: reference server, `pdti` type enum (item has been produced).
    pub const CRAFTED: u8 = 11;
}

/// `shop_end <kind>`, server to client: the client closes a window (0 a player's, 1 an NPC's, 2 an item's).
///
/// Source: reference server, the shop end packet and its type enum (player 0, NPC 1).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "shop_end")]
pub struct ShopEnd {
    /// The kind of window.
    pub kind: u8,
}

/// `guri 19 <entity> <sound> 0`, server to client: the client plays a sound.
///
/// Source: reference server, the sound packet (`guri 19 1 <id> <sound> 0`) and its sound enum (1324 crafted, 1326 a
/// skill learned).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "guri")]
pub struct Sound {
    /// `19`.
    pub kind: u8,
    /// Who plays it.
    pub entity: EntityRef,
    /// The sound.
    pub sound: u16,
    /// Always `0`.
    pub unknown_4: u8,
}

impl Sound {
    /// The `guri` kind of a sound.
    pub const KIND: u8 = 19;
    /// An item crafted.
    pub const CRAFTED: u16 = 1324;
    /// A skill learned.
    pub const SKILL_LEARNED: u16 = 1326;
}

/// `wopen <code> <slot> 0`, server to client: a window an item opened (a producer item's crafting list, `wopen 28
/// <slot> 0`).
///
/// Source: reference server, the producer item's handler (`wopen` with the window, the item's slot and `0`); the
/// client reads two fields and the optional third.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "wopen")]
pub struct ItemWindow {
    /// The window's code.
    pub code: u8,
    /// The slot of the item that opened it.
    pub slot: u8,
    /// Always `0`.
    pub unknown_2: u8,
}
