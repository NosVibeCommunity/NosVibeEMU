//! What the client asks of its items.
//!
//! Sources: reference server, the client packets of its inventory handlers (`wear`, `remove`, `mvi`, `mve`, `b_i`,
//! `eqinfo`). Pockets travel as their codes (`ids::Pocket`); a code no pocket has is the handler's to refuse.

use proto_derive::Packet;

/// `wear`, client to server: put on the item of an equipment pocket slot. `bind` is the answer to the bind question
/// (`qna` with `#wear^<slot>^0^1`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "wear")]
pub struct Wear {
    /// The equipment pocket's slot.
    pub slot: u8,
    /// `0` for the character; a partner's number otherwise.
    pub pet: u8,
    /// `1` when the player agreed to bind the item.
    pub bind: Option<bool>,
}

/// `wear_pc`, client to server: a partner puts on the specialist card of a slot of the specialist pocket.
///
/// Source: reference server, the partner card wear packet (the slot, then the partner's slot plus one).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "wear_pc")]
pub struct WearCard {
    /// The specialist pocket's slot.
    pub slot: u8,
    /// The partner's slot plus one.
    pub pet: u8,
}

/// `remove`, client to server: take off the item of a worn slot.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "remove")]
pub struct TakeOff {
    /// The worn slot (`ids::EquipSlot`'s code).
    pub slot: u8,
    /// `0` for the character; a partner's number otherwise.
    pub pet: u16,
}

/// `mvi`, client to server: move `amount` of the item of a slot to another slot of the same pocket.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "mvi")]
pub struct MoveItem {
    /// The pocket's code.
    pub pocket: u8,
    /// The slot moved from.
    pub slot: u16,
    /// How many.
    pub amount: u16,
    /// The slot moved to.
    pub to: u8,
}

/// `mve`, client to server: move the item of a slot to a slot of another pocket (equipment, specialist, costume).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "mve")]
pub struct MoveBetweenPockets {
    /// The pocket moved from (its code).
    pub pocket: u8,
    /// The slot moved from.
    pub slot: u16,
    /// The pocket moved to (its code).
    pub to_pocket: u8,
    /// The slot moved to.
    pub to: u16,
}

/// `b_i`, client to server: destroy the item of a slot. Without `step` the server asks; `1` is the first answer,
/// `2` the second (the item is destroyed), `5` is "no".
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "b_i")]
pub struct DestroyItem {
    /// The pocket's code.
    pub pocket: u8,
    /// The slot.
    pub slot: u8,
    /// Where the dialog stands.
    pub step: Option<u8>,
}

/// `eqinfo`, client to server: the information window of an item.
///
/// `kind`: `0` a worn slot, `1` an equipment pocket slot, `2` an item sold by an NPC (by its number in `slot`), `5`
/// the trade window, `6` a player's shop, `7` a partner's worn item, `8` and `9` warehouses, `10` a specialist
/// pocket slot, `11` a costume pocket slot, `12` the family warehouse.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "eqinfo")]
pub struct ItemInfoRequest {
    /// Where the item is.
    pub kind: u8,
    /// The slot (or the item's number, for `kind` 2).
    pub slot: u16,
    /// A partner's worn slot (`kind` 7).
    pub partner_slot: Option<u8>,
    /// The shop's owner (`kind` 6).
    pub shop_owner: Option<u64>,
}

/// `u_i <entity kind> <user> <pocket> <slot> [<option> …]`, client to server: use the item of a pocket slot (a
/// double click, or an answer to a question the use asked: `qna #u_i^…`). The fields after the slot are the use's own.
///
/// Source: reference server, the item use packet (pocket and slot at the third and fourth fields, the whole line
/// split for the rest).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "u_i")]
pub struct UseItem<'a> {
    /// The user's entity kind (`1` a character).
    pub entity_kind: u8,
    /// The user's ID (its character).
    pub user: i64,
    /// The pocket's code.
    pub pocket: u8,
    /// The slot.
    pub slot: u8,
    /// The rest of the line.
    #[packet(rest)]
    pub rest: Option<proto::Rest<'a>>,
}
