//! The upgrades (task 7.5, `docs/spec/upgrades/equipment.md`): the client's `up_gr` and the answers its attempts and
//! the upgrade items' uses send that no other domain has (`shop_end`, `pdti`, the item-pick and shell-effect `guri`).
//!
//! Sources: reference server, the `up_gr` client packet and its type enum, the shop end, production information and
//! guri server packets and their generators.

use proto::{DecodeError, Field, Reader, Writer};
use proto_derive::Packet;
use std::borrow::Cow;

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

/// `guri <kind> <argument> <value> <character>`, server to client: an item's use answered on the player (`guri 13 1 1`:
/// a destroyed specialist card revived; `guri 17 1 <slot>`: an item released from its fixed level).
///
/// Source: reference server, the upgrade item handler (`SendGuriPacket(13, 1, 1)`, `SendGuriPacket(17, 1, slot)`) and
/// its generic character guri packet (type, argument, value, character).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "guri")]
pub struct ItemUseEffect {
    /// The kind: [`ItemUseEffect::REVIVED`] or [`ItemUseEffect::RELEASED`].
    pub kind: u8,
    /// Always `1`.
    pub argument: u8,
    /// `1` for a revival, the item's slot for a release.
    pub value: u16,
    /// The player.
    pub character: u64,
}

impl ItemUseEffect {
    /// A destroyed card revived.
    pub const REVIVED: u8 = 13;
    /// A fixed item released.
    pub const RELEASED: u8 = 17;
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

/// One shell line of the shell upgrade window: `<rank>.<option>.<value>.<weight>` (an armour option's code less 50,
/// as `e_info` numbers them).
///
/// Source: second reference server, the shell upgrade packet's lines (category, type, value, weight).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(sep = '.')]
pub struct WeightedShellLine {
    /// The line's rank (its grade's, as `e_info`).
    pub rank: u8,
    /// The option.
    pub option: u8,
    /// Its value.
    pub value: i32,
    /// Its shell upgrade weight, 0 to 2.
    pub weight: u8,
}

/// The lines of `su_suc`, separated by spaces (none: nothing written).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct WeightedShellLines<'a>(pub Cow<'a, [WeightedShellLine]>);

impl<'a> Field<'a> for WeightedShellLines<'a> {
    fn encode(&self, w: &mut Writer<'_>) {
        for (index, line) in self.0.iter().enumerate() {
            if index > 0 {
                w.separator(b' ');
            }
            line.encode(w);
        }
    }

    fn decode(r: &mut Reader<'a>) -> Result<Self, DecodeError> {
        let mut lines = Vec::new();
        while r.peek().is_some_and(|token| token.contains('.')) {
            lines.push(WeightedShellLine::decode(r)?);
        }
        Ok(Self(Cow::Owned(lines)))
    }
}

/// `su_suc <when> <side> <total weight> <count> <lines> 100`, server to client: the shell upgrade window's item: `1`
/// before an attempt (the answer to `req_info 14`), `2` after a success; side `0` weapon, `1` armour.
///
/// Source: second reference server, the shell upgrade success packet generator (`su_suc {1|2} {0|1} {weight}
/// {count}{ lines} 100`).
#[derive(Packet, Clone, Debug, PartialEq, Eq)]
#[packet(header = "su_suc")]
pub struct ShellUpgradeWindow<'a> {
    /// [`ShellUpgradeWindow::BEFORE`] or [`ShellUpgradeWindow::AFTER`].
    pub when: u8,
    /// `0` a weapon, `1` an armour.
    pub side: u8,
    /// The lines' total weight.
    pub weight: u8,
    /// How many lines.
    pub count: u8,
    /// The lines.
    pub lines: WeightedShellLines<'a>,
    /// Always `100`.
    pub closing: u8,
}

impl ShellUpgradeWindow<'_> {
    /// The item before an attempt.
    pub const BEFORE: u8 = 1;
    /// The item after a success.
    pub const AFTER: u8 = 2;
}

/// `ru_suc 0 <rune line> 2448 <item> <level>`, server to client: a carving succeeded: the line it gave (as `e_info`
/// writes a rune line) and the carved level after.
///
/// Source: reference server, the rune success packet (unknown 0, rune string, dialog 2448, item, upgrade) and the
/// carving handlers.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "ru_suc")]
pub struct RuneCarved {
    /// Always `0`.
    pub unknown: u8,
    /// The line drawn.
    pub line: crate::items::info::RuneEntry,
    /// Always [`RuneCarved::DIALOG`].
    pub dialog: u16,
    /// The item.
    pub item: u32,
    /// Its carved level after.
    pub level: u8,
}

impl RuneCarved {
    /// The dialog the reference names.
    pub const DIALOG: u16 = 2448;
}

/// `guri 12 1 <character> <window> <mode>`, server to client: a scroll used from the inventory opens its window (the
/// shell upgrade scrolls: window [`OpenScrollWindow::SHELL`] with the mode; every other scroll its own window, mode 0).
///
/// Source: reference server, the upgrade item handler (`guri 12` with the scroll's effect value) and its guri packet
/// for type 12 (`guri 12 1 <character> <value> <second value>`); the second reference server for the shell upgrade
/// scrolls (`guri 12 1 <character> 118 <150|151|152>`). The other windows are the effect values the reference's item
/// loader gives those scrolls (the client's item data has none): 26 equipment, 27 and 28 the lower and higher
/// specialist scrolls, 61 gold, 89, 93 and 107 the rune scrolls, 90 the tattoo safeguard, 100 the dragon specialist
/// scroll (council P7B U4, U5).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "guri")]
pub struct OpenScrollWindow {
    /// Always `12`.
    pub kind: u8,
    /// Always `1`.
    pub argument: u8,
    /// The player.
    pub character: u64,
    /// The window.
    pub window: u16,
    /// Its mode (`0` for none).
    pub mode: u16,
}

impl OpenScrollWindow {
    /// The shell upgrade window.
    pub const SHELL: u16 = 118;
    /// The equipment protection scroll's upgrade window (the client then sends `up_gr 20`).
    pub const EQUIPMENT: u16 = 26;
    /// The lower specialist protection scroll's window (`up_gr 25`).
    pub const SPECIALIST_LOWER: u16 = 27;
    /// The higher specialist protection scroll's window (`up_gr 26`).
    pub const SPECIALIST_HIGHER: u16 = 28;
    /// The gold scroll's upgrade window (`up_gr 43`).
    pub const EQUIPMENT_GOLD: u16 = 61;
    /// The premium rune scroll's carving window (`up_gr 84`).
    pub const RUNES_PREMIUM: u16 = 89;
    /// The tattoo safeguard scroll's window (`up_gr 85`).
    pub const TATTOO: u16 = 90;
    /// The rune of fortune scroll's carving window (`up_gr 86`).
    pub const RUNES_FORTUNE: u16 = 93;
    /// The dragon specialist scroll's window (`up_gr 90`).
    pub const SPECIALIST_DRAGON: u16 = 100;
    /// The super premium rune scroll's carving window (`up_gr 91`).
    pub const RUNES_SUPER_PREMIUM: u16 = 107;
}

/// `req_info <kind> <target> …`, client to server: what the client asks to be shown (`14`: the shell upgrade window's
/// item at an equipment slot, answered by `su_suc 1`).
///
/// Source: reference server, the information request packet (type, target, mate); the second reference server for
/// type 14.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "req_info")]
pub struct InfoRequest {
    /// Its kind ([`InfoRequest::SHELL_UPGRADE`]).
    pub kind: u8,
    /// Its target (kind 14: the equipment slot).
    pub target: i64,
    /// A third field some kinds send.
    pub extra: Option<i64>,
}

impl InfoRequest {
    /// The shell upgrade window's item.
    pub const SHELL_UPGRADE: u8 = 14;
}

/// `tchange <kind> <tattoo skill> [<target>]`, client to server: change a tattoo's pattern: `1` to a chosen skill of
/// its design (the target), `2` to a random one, `0` to a random skill of another design (the target is that
/// design's cast ID; the Land of Ancients' crystals).
///
/// Source: reference server, the tattoo change packet (change type, tattoo, target) and its type enum (pattern 0,
/// select 1, random 2).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "tchange")]
pub struct TattooChange {
    /// [`TattooChange::PATTERN`], [`TattooChange::SELECT`] or [`TattooChange::RANDOM`].
    pub kind: u8,
    /// The tattoo's skill.
    pub skill: u16,
    /// The chosen skill ([`TattooChange::SELECT`]) or cast ID ([`TattooChange::PATTERN`]).
    pub target: Option<u16>,
}

impl TattooChange {
    /// Change to a random skill of the design of another cast.
    pub const PATTERN: u8 = 0;
    /// Change to a chosen skill of the design.
    pub const SELECT: u8 = 1;
    /// Change to a random skill of the design.
    pub const RANDOM: u8 = 2;
}
