//! `up_gr`: the type table and its gates (D144, `docs/spec/upgrades/equipment.md` §2).
//!
//! One packet, one table: each type names its handler and what may open it. A type outside the table, or with no
//! window that allows it: nothing but the end of the working animation (the reference's answer to what it does not
//! do). A player whose earlier answer is still held: the busy line (D141). Then the type's handler runs its attempt
//! ([`crate::attempt`]).

use crate::attempt::refuse;
use crate::{cards, conversion, equipment, messages, perfection, rarity, runes, shell_upgrade, sum, tattoos};
use game_api::items::ItemPlace;
use game_api::{Ctx, NpcKey, OpenWindow, PacketError, PlayerKey, WindowKind};
use ids::Pocket;
use packets::chat::ChatColor;
use packets::npcs::{run_kind, window_code};
use packets::upgrades::{UpgradeRequest, upgrade_type};

/// A type's handler: the player and the request, after the gate and the busy check.
pub type Handler = for<'s> fn(&mut Ctx<'s>, PlayerKey, &UpgradeRequest) -> Result<(), PacketError>;

/// What may open a type.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gate {
    /// A window of one of these `wopen` codes is open: an NPC's (its NPC on the player's map within reach, alive:
    /// `Ctx::npc_in_reach`, D132, and still offering the button or shop service that opened it: `Ctx::npc_offers_run`), or an item's (the item still at its place, D133).
    Window(&'static [u8]),
    /// A window the client opens itself from an item it holds (the scroll variants of tasks 7.6 and 7.7, "double-click
    /// this scroll to open the window"): no window is recorded, the handler checks the item instead (D133, D145). The
    /// player must be alive on a map.
    Item,
}

/// A row of the type table.
#[derive(Clone, Copy, Debug)]
pub struct UpgradeType {
    /// The `up_gr` type ([`upgrade_type`]).
    pub kind: u8,
    /// What may open it.
    pub gate: Gate,
    /// Its handler.
    pub handler: Handler,
}

/// The windows the equipment upgrade comes from: the NPC's upgrade window (`n_run 2`), or the scroll variant's own
/// (`wopen 20` or `43` through `n_run 12`, which the client sends from the same window when the player has the
/// scroll).
const EQUIPMENT_WINDOWS: &[u8] = &[window_code::UPGRADE, upgrade_type::EQUIPMENT_SCROLL];
const GOLD_SCROLL_WINDOWS: &[u8] = &[window_code::UPGRADE, upgrade_type::EQUIPMENT_GOLD_SCROLL];
/// The windows rarity's scroll variant comes from: the NPC's rarity window, or its own (`wopen 21`).
const RARITY_WINDOWS: &[u8] = &[window_code::RARITY, upgrade_type::RARITY_SCROLL];

/// The windows the card upgrade comes from: the NPC's card upgrade window (`n_run 12 9`), or the scroll variant's own
/// (`wopen 25`, `26` or `90` through `n_run 12`), as the equipment's scroll variants.
const CARD_WINDOWS: &[u8] = &[window_code::SPECIALIST_UPGRADE];
const CARD_LOWER_WINDOWS: &[u8] = &[window_code::SPECIALIST_UPGRADE, upgrade_type::SPECIALIST_LOWER_SCROLL];
const CARD_HIGHER_WINDOWS: &[u8] = &[window_code::SPECIALIST_UPGRADE, upgrade_type::SPECIALIST_HIGHER_SCROLL];
const CARD_DRAGON_WINDOWS: &[u8] = &[window_code::SPECIALIST_UPGRADE, upgrade_type::SPECIALIST_DRAGON_SCROLL];
/// The free scrolls' windows: each the scroll's own, opened by its `u_i` (`wopen 35`, `38`, `42`).
const FREE_WINDOWS: [&[u8]; 3] = [
    &[upgrade_type::SPECIALIST_FREE[0]],
    &[upgrade_type::SPECIALIST_FREE[1]],
    &[upgrade_type::SPECIALIST_FREE[2]],
];

/// The partner conversion's window (`wopen 0`, the reference's "partner exchange").
pub const PARTNER_WINDOW: u8 = 0;

/// The type table, by type. Tasks 7.6 (shells 104, runes 83/84/86/91, tattoos 81/82/85) and 7.7 (cards 9, 25, 26,
/// 90, the free scrolls 35/38/42, perfection 41) add their rows here.
///
/// The fairy upgrade, the fairy enchantment and the Act 6 fairy creation (`up_gr 50`–`52`) are the owner's (D151):
/// their rows go here when they are built. Costume fusion (53) and partner card fusion (93) are out (D151).
pub const TYPES: &[UpgradeType] = &[
    UpgradeType {
        kind: upgrade_type::SPECIALIST,
        gate: Gate::Window(CARD_WINDOWS),
        handler: cards::request,
    },
    UpgradeType {
        kind: upgrade_type::SPECIALIST_LOWER_SCROLL,
        gate: Gate::Window(CARD_LOWER_WINDOWS),
        handler: cards::request,
    },
    UpgradeType {
        kind: upgrade_type::SPECIALIST_HIGHER_SCROLL,
        gate: Gate::Window(CARD_HIGHER_WINDOWS),
        handler: cards::request,
    },
    UpgradeType {
        kind: upgrade_type::SPECIALIST_DRAGON_SCROLL,
        gate: Gate::Window(CARD_DRAGON_WINDOWS),
        handler: cards::request,
    },
    UpgradeType {
        kind: upgrade_type::SPECIALIST_FREE[0],
        gate: Gate::Window(FREE_WINDOWS[0]),
        handler: cards::free,
    },
    UpgradeType {
        kind: upgrade_type::SPECIALIST_FREE[1],
        gate: Gate::Window(FREE_WINDOWS[1]),
        handler: cards::free,
    },
    UpgradeType {
        kind: upgrade_type::SPECIALIST_FREE[2],
        gate: Gate::Window(FREE_WINDOWS[2]),
        handler: cards::free,
    },
    UpgradeType {
        kind: upgrade_type::PERFECTION,
        gate: Gate::Window(&[window_code::PERFECTION]),
        handler: perfection::request,
    },
    UpgradeType {
        kind: upgrade_type::PARTNER_CONVERSION,
        gate: Gate::Window(&[PARTNER_WINDOW]),
        handler: conversion::request,
    },
    UpgradeType {
        kind: upgrade_type::EQUIPMENT,
        gate: Gate::Window(&[window_code::UPGRADE]),
        handler: equipment::request,
    },
    UpgradeType {
        kind: upgrade_type::CELLON,
        gate: Gate::Window(&[window_code::JEWELLERY]),
        handler: crate::cellons::request,
    },
    UpgradeType {
        kind: upgrade_type::RARITY,
        gate: Gate::Window(&[window_code::RARITY]),
        handler: rarity::request,
    },
    UpgradeType {
        kind: upgrade_type::SUM,
        gate: Gate::Window(&[window_code::SUM]),
        handler: sum::request,
    },
    UpgradeType {
        kind: upgrade_type::EQUIPMENT_SCROLL,
        gate: Gate::Window(EQUIPMENT_WINDOWS),
        handler: equipment::request,
    },
    UpgradeType {
        kind: upgrade_type::RARITY_SCROLL,
        gate: Gate::Window(RARITY_WINDOWS),
        handler: rarity::request,
    },
    UpgradeType {
        kind: upgrade_type::EQUIPMENT_GOLD_SCROLL,
        gate: Gate::Window(GOLD_SCROLL_WINDOWS),
        handler: equipment::request,
    },
    // Tattoos, rune carving and the shell upgrade (task 7.6): windows the client opens itself (the scrolls' `guri
    // 12`, the tattoo and rune windows); no NPC window is recorded for them (`docs/spec/upgrades/runes.md`, open
    // question), so the attempt checks its items.
    UpgradeType {
        kind: upgrade_type::TATTOO_LEARN,
        gate: Gate::Item,
        handler: tattoos::learn,
    },
    UpgradeType {
        kind: upgrade_type::TATTOO,
        gate: Gate::Item,
        handler: tattoos::request,
    },
    UpgradeType {
        kind: upgrade_type::TATTOO_PROTECTED,
        gate: Gate::Item,
        handler: tattoos::request,
    },
    UpgradeType {
        kind: upgrade_type::RUNES,
        gate: Gate::Item,
        handler: runes::request,
    },
    UpgradeType {
        kind: upgrade_type::RUNES_PREMIUM,
        gate: Gate::Item,
        handler: runes::request,
    },
    UpgradeType {
        kind: upgrade_type::RUNES_SCROLL,
        gate: Gate::Item,
        handler: runes::request,
    },
    UpgradeType {
        kind: upgrade_type::RUNES_SUPER_PREMIUM,
        gate: Gate::Item,
        handler: runes::request,
    },
    UpgradeType {
        kind: upgrade_type::SHELL,
        gate: Gate::Item,
        handler: shell_upgrade::request,
    },
];

/// The row of a type.
#[must_use]
pub fn row(kind: u8) -> Option<&'static UpgradeType> {
    TYPES.iter().find(|row| row.kind == kind)
}

/// `up_gr <type> …`: the type's row, its gate, the busy check, then its handler.
///
/// Source: reference server, the upgrade packet handler (an unknown type, a missing item: the end-dancing `guri`;
/// no window or distance check: a defect not copied, D132, D144).
///
/// # Errors
/// [`PacketError::Malformed`] when the line is not an `up_gr`; [`PacketError::NotNow`] for a type outside the table,
/// a closed gate or a held answer; the handler's own.
pub fn request(ctx: &mut Ctx<'_>, player: PlayerKey, line: &str) -> Result<(), PacketError> {
    let packet: UpgradeRequest = game_api::decode(line)?;
    let Some(row) = row(packet.kind) else {
        refuse::end_dancing(ctx, player);
        return Err(PacketError::NotNow);
    };
    if !gate_open(ctx, player, row.gate) {
        refuse::end_dancing(ctx, player);
        return Err(PacketError::NotNow);
    }
    if ctx.durable(player).is_err() {
        refuse::say(ctx, player, ChatColor::YELLOW, messages::BUSY);
        refuse::end_dancing(ctx, player);
        return Err(PacketError::NotNow);
    }
    (row.handler)(ctx, player, &packet)
}

/// Whether `gate` lets `player` make the attempt now.
#[must_use]
pub fn gate_open(ctx: &Ctx<'_>, player: PlayerKey, gate: Gate) -> bool {
    let Some(p) = ctx.player(player) else { return false };
    if p.hp == 0 || p.location().is_none() {
        return false;
    }
    match gate {
        Gate::Item => true,
        Gate::Window(codes) => match p.window() {
            Some(&OpenWindow {
                window: WindowKind::Npc { code },
                npc: Some(npc),
                ..
            }) => {
                codes.contains(&code) && ctx.npc_in_reach(player, npc).is_ok() && still_offered(ctx, player, npc, code)
            }
            Some(&OpenWindow {
                window: WindowKind::Item { code, pocket, slot },
                ..
            }) => codes.contains(&code) && p.items().get(ItemPlace::Pocket(pocket, slot)).is_some(),
            _ => false,
        },
    }
}

/// Whether `npc` still offers the button that opens its window `code`, in the content the step reads: a reload that
/// takes the button or its shop sign's service away closes the way in (as the shop windows, council P7A N9). The window
/// does not keep the button's argument: the upgrade and jewellery windows (`n_run 2`, `n_run 10`, whatever their
/// argument) check the kind, a window opened by `n_run 12 <code>` its code (`Ctx::npc_offers_run`: the dialog's
/// buttons, then the sign's services).
fn still_offered(ctx: &Ctx<'_>, player: PlayerKey, npc: NpcKey, code: u8) -> bool {
    let kind = match code {
        window_code::UPGRADE => run_kind::UPGRADE,
        window_code::JEWELLERY => run_kind::JEWELLERY,
        _ => return ctx.npc_offers_run(player, npc, i32::from(run_kind::OPEN_WINDOW), i32::from(code)),
    };
    let kind = i32::from(kind);
    ctx.npc_offers_run(player, npc, kind, 0)
        || ctx
            .npc_dialog(player, npc)
            .is_some_and(|dialog| dialog.offers_run_kind(kind))
}

/// The place an `up_gr` names with a pocket code and a slot, if both are in range.
#[must_use]
pub fn place(pocket: i32, slot: i32) -> Option<ItemPlace> {
    let pocket = Pocket::from_code(u8::try_from(pocket).ok()?)?;
    let slot = u8::try_from(slot).ok()?;
    Some(ItemPlace::Pocket(pocket, slot))
}
