//! Talking to NPCs and the windows their dialogs open (task 7.3, `docs/spec/npcs/dialogs.md` and `windows.md`).
//!
//! Sources: reference server, the client's `npc_req` and `n_run` packets, the server's `npc_req`, `wopen` and NPC
//! `shop` packets and their generators.

use crate::monsters::NpcTag;
/// The shop sign's name is the rest of its line.
pub use proto::Rest;
use proto_derive::Packet;

/// `npc_req <entity kind> <id>`, client to server: the player clicked an entity to talk to it (`2` an NPC; `1` a
/// player's shop, Phase 8's).
///
/// Source: reference server, the `npc_req` client packet (visual type, target ID).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "npc_req")]
pub struct TalkRequest {
    /// The entity kind (`ids`' entity kind codes: 1 a player, 2 an NPC).
    pub entity_kind: u8,
    /// Its client ID.
    pub id: i64,
}

impl TalkRequest {
    /// The entity kind of an NPC.
    pub const NPC: u8 = 2;
}

/// `npc_req 2 <id> <dialog>`, server to client: the NPC's dialog, which the client draws from its `npctalk.dat`.
///
/// Source: reference server, the NPC dialog packet (visual type 2, the NPC's ID, the dialog).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "npc_req")]
pub struct NpcDialog {
    /// `2`.
    pub kind: NpcTag,
    /// The NPC's client ID.
    pub id: u32,
    /// The dialog.
    pub dialog: u32,
}

/// `n_run <kind> <arg> [<entity kind> <id> [<confirmation>]]`, client to server: a dialog's button (`n_run <kind>
/// <arg> 2 <npc>`), or an answer the server asked for (`n_run 4 …` from the mate window, with entity kind 3).
///
/// Source: reference server, the `n_run` packet (run type, argument, visual type, NPC ID, confirmation).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "n_run")]
pub struct DialogRun {
    /// The run kind: [`DialogRun::MATE`] for a mate's actions.
    pub run: u16,
    /// The argument (a mate's action for kind 4).
    pub action: i32,
    /// The entity kind (`2` an NPC; `3` for a mate's actions, as the reference server's prompts write it).
    pub entity_kind: Option<u8>,
    /// The entity's ID.
    pub id: Option<i64>,
    /// The confirmation some answers carry.
    pub confirmation: Option<u8>,
}

impl DialogRun {
    /// The run kind of a mate's actions.
    pub const MATE: u16 = 4;
}

/// The `n_run` kinds of Phase 7 (D133). Source: reference server, its NPC run type enum.
pub mod run_kind {
    /// The upgrade window (`wopen 1`).
    pub const UPGRADE: u16 = 2;
    /// The jewellery (cellon) window (`wopen 3`).
    pub const JEWELLERY: u16 = 10;
    /// The window the argument names (`wopen <arg>`).
    pub const OPEN_WINDOW: u16 = 12;
    /// The crafting list (`wopen 27`, `m_list 2`): the shops system's.
    pub const CRAFTING: u16 = 14;
}

/// The `wopen` codes Phase 7 opens. Source: reference server, its window type enum.
pub mod window_code {
    /// The equipment upgrade window.
    pub const UPGRADE: u8 = 1;
    /// The jewellery (cellon) window.
    pub const JEWELLERY: u8 = 3;
    /// The rarity (gambling) window.
    pub const RARITY: u8 = 7;
    /// The glove and boot sum.
    pub const SUM: u8 = 8;
    /// The specialist upgrade window.
    pub const SPECIALIST_UPGRADE: u8 = 9;
    /// An NPC's crafting list.
    pub const CRAFTING: u8 = 27;
    /// A producer item's crafting list.
    pub const ITEM_CRAFTING: u8 = 28;
    /// Specialist perfection.
    pub const PERFECTION: u8 = 41;
}

/// `wopen <code> <data>`, server to client: open a window of the client (D133).
///
/// Source: reference server, the window packets (`wopen <type> 0`, and `wopen <type> <data>` for an item's window).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "wopen")]
pub struct OpenWindow {
    /// The window's code ([`window_code`]).
    pub code: u8,
    /// Its data (`0`, or the slot of the item that opened it).
    pub data: i32,
}

/// `shop 2 <id> 1 <menu> <sign> <name>`, server to client: the sign over an NPC with a shop, after its `in` (D135).
///
/// Source: reference server, the NPC shop packet (visual type 2, the NPC's ID, `1`, the menu type, the shop type
/// from the client's `shoptype.dat`, the name) and the map's entity listing (after the NPC's `in`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "shop")]
pub struct ShopSign<'a> {
    /// `2`.
    pub kind: NpcTag,
    /// The NPC's client ID.
    pub id: u32,
    /// `1`: the sign shows.
    pub open: u8,
    /// The menu kind.
    pub menu: u8,
    /// The sign's look.
    pub sign: u8,
    /// The shop's name (to the end of the line: it may hold spaces).
    #[packet(rest)]
    pub name: Rest<'a>,
}
