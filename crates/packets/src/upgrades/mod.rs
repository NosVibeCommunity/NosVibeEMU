//! The upgrades (task 7.5, `docs/spec/upgrades/equipment.md`): the client's `up_gr` and the answers its attempts and
//! the upgrade items' uses send that no other domain has (`shop_end`, `pdti`, the item-pick and shell-effect `guri`).
//!
//! Sources: reference server, the `up_gr` client packet and its type enum, the shop end, production information and
//! guri server packets and their generators.

use proto_derive::Packet;

/// `up_gr <type> <pocket> <slot> [<pocket 2> <slot 2> <pocket 3> <slot 3>]`, client to server: an upgrade attempt
/// (D144). Each type reads the fields its own way: most name the item at `pocket`/`slot`; the sum names the second
/// item at `pocket2`/`slot2`; cellons name the jewel's pocket in `pocket`, its slot in `pocket2` and the cellon in
/// `pocket3`/`slot3`; rarity reads `pocket2` as the confirmation of its question; rune carving and tattoos read
/// `pocket` as a mode. Kept as plain numbers: the type's handler reads them.
///
/// Source: reference server, the `up_gr` packet (upgrade type, inventory type, slot, inventory type 2, slot 2,
/// cellon inventory type, cellon slot) and its handler.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "up_gr")]
pub struct UpgradeRequest {
    /// The upgrade type ([`upgrade_type`]).
    pub kind: u8,
    /// The first field: a pocket, or a mode.
    pub pocket: i32,
    /// The second field: a slot.
    pub slot: i32,
    /// The third field, if sent.
    pub pocket2: Option<i32>,
    /// The fourth field, if sent.
    pub slot2: Option<i32>,
    /// The fifth field, if sent.
    pub pocket3: Option<i32>,
    /// The sixth field, if sent.
    pub slot3: Option<i32>,
}

/// The `up_gr` types. Source: reference server, its upgrade packet type enum; the shell upgrade (104) from the
/// second reference server (D148).
pub mod upgrade_type {
    /// An item becomes its partner version.
    pub const PARTNER_CONVERSION: u8 = 0;
    /// Equipment upgrade, unprotected.
    pub const EQUIPMENT: u8 = 1;
    /// A cellon put in a jewel.
    pub const CELLON: u8 = 3;
    /// Rarity gambling.
    pub const RARITY: u8 = 7;
    /// The glove and boot sum.
    pub const SUM: u8 = 8;
    /// Specialist card upgrade, unprotected.
    pub const SPECIALIST: u8 = 9;
    /// Equipment upgrade with the protection scroll.
    pub const EQUIPMENT_SCROLL: u8 = 20;
    /// Rarity gambling with the protection scroll.
    pub const RARITY_SCROLL: u8 = 21;
    /// Specialist card upgrade with the lower scroll.
    pub const SPECIALIST_LOWER_SCROLL: u8 = 25;
    /// Specialist card upgrade with the higher scroll.
    pub const SPECIALIST_HIGHER_SCROLL: u8 = 26;
    /// The free card scrolls (chicken, pyjama, pirate).
    pub const SPECIALIST_FREE: [u8; 3] = [35, 38, 42];
    /// Specialist perfection.
    pub const PERFECTION: u8 = 41;
    /// Equipment upgrade with the gold scroll.
    pub const EQUIPMENT_GOLD_SCROLL: u8 = 43;
    /// Learning a tattoo.
    pub const TATTOO_LEARN: u8 = 81;
    /// A tattoo's upgrade (mode 1) or removal (mode 2).
    pub const TATTOO: u8 = 82;
    /// Rune carving (mode 1) or removal (mode 2).
    pub const RUNES: u8 = 83;
    /// Rune carving with the premium scroll.
    pub const RUNES_PREMIUM: u8 = 84;
    /// A tattoo's protected upgrade.
    pub const TATTOO_PROTECTED: u8 = 85;
    /// Rune carving with the fortune scroll.
    pub const RUNES_SCROLL: u8 = 86;
    /// Specialist card upgrade with the dragon scroll.
    pub const SPECIALIST_DRAGON_SCROLL: u8 = 90;
    /// Rune carving with the super premium scroll.
    pub const RUNES_SUPER_PREMIUM: u8 = 91;
    /// The shell upgrade (second reference server).
    pub const SHELL: u8 = 104;
}

/// `shop_end <kind>`, server to client: closes the window an attempt was made in: `0` the player's own (the
/// window stays for another try), `1` an NPC's, `2` an item's (its scroll is gone).
///
/// Source: reference server, the shop end packet and its type enum (player 0, NPC 1, item 2).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "shop_end")]
pub struct ShopEnd {
    /// Which window: [`ShopEnd::PLAYER`], [`ShopEnd::NPC`], [`ShopEnd::ITEM`].
    pub kind: u8,
}

impl ShopEnd {
    /// The player's window.
    pub const PLAYER: Self = Self { kind: 0 };
    /// An NPC's window.
    pub const NPC: Self = Self { kind: 1 };
    /// An item's window.
    pub const ITEM: Self = Self { kind: 2 };
}

/// `pdti <kind> <item> <amount> <slot> <upgrade> <rarity>`, server to client: the result of a production the client
/// shows in its window (the sum's fused gloves or boots: kind [`Produced::FUSED`]).
///
/// Source: reference server, the production information packet (type, vnum, amount, wear slot, upgrade, rare) and its
/// type enum (`ResistancesAreFused` 10, `ConvertedIntoPartnerEquip` 9).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "pdti")]
pub struct Produced {
    /// What was produced: [`Produced::FUSED`], ...
    pub kind: u8,
    /// The item.
    pub item: u32,
    /// How many.
    pub amount: u16,
    /// The slot the reference writes (the sum: an item's pocket slot).
    pub slot: i16,
    /// Its upgrade.
    pub upgrade: u8,
    /// Its rarity.
    pub rarity: i8,
}

impl Produced {
    /// Two gloves or boots fused (the sum).
    pub const FUSED: u8 = 10;
}

/// `guri 18 <argument> 0 <character>`, server to client: the client asks the player to pick an item for the item just
/// used, then sends the item's `guri` (perfume: argument `1`, answered by `guri 205`; the rainbow pearl: `0`, answered
/// by `guri 204`).
///
/// Source: reference server, the perfume and rainbow pearl item handlers (`guri 18 1`, `guri 18`) and the generic
/// character guri packet (type, argument, value, character).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "guri")]
pub struct PickItem {
    /// Always `18`.
    pub kind: u8,
    /// Which pick: [`PickItem::PERFUME`] or [`PickItem::PEARL`].
    pub argument: u8,
    /// Always `0`.
    pub value: u8,
    /// The player.
    pub character: u64,
}

impl PickItem {
    /// The perfume's pick.
    pub const PERFUME: u8 = 1;
    /// The rainbow pearl's pick.
    pub const PEARL: u8 = 0;
}

/// `guri 17 0 0 <argument>`, server to client: the effect of an item's lines changed (an eraser, a shell put on).
///
/// Source: reference server, the shell effect guri packet (type 17, two zeros, the argument; `guri 17 1` after the
/// cellon eraser).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "guri")]
pub struct LinesEffect {
    /// Always `17`.
    pub kind: u8,
    /// Always `0`.
    pub unknown_1: u8,
    /// Always `0`.
    pub unknown_2: u8,
    /// The argument (`1`).
    pub argument: i16,
}

impl LinesEffect {
    /// `guri 17 0 0 1`.
    pub const CHANGED: Self = Self {
        kind: 17,
        unknown_1: 0,
        unknown_2: 0,
        argument: 1,
    };
}

/// The client's `guri` kinds the upgrade items answer with (D134: registered by the upgrades system on presence's
/// `guri`). Source: reference server, its guri handlers (perfume 205, rainbow pearl 204).
pub mod guri_kind {
    /// The rainbow pearl's item (`guri 204 <pocket> <slot>`, task 7.6).
    pub const PEARL: u16 = 204;
    /// The perfume's item (`guri 205 <argument> <slot> <pocket>`).
    pub const PERFUME: u16 = 205;
}
