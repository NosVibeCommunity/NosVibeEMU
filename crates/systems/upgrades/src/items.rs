//! The upgrade items' uses (D134, D146–D149): the items of the upgrade tables share the content's use key (kind
//! `special`, effect 0, as the reference's general item handler, which tells them apart by number), so the upgrades
//! system registers that key once and finds the item in its own table. Each row names how to read its item number from
//! the content. Tasks 7.6 and 7.7 add their items (pearls, erasers, solvents, the anvil and hammer, wings, sigils) as
//! rows.

use crate::{Reads, cards, cellons, perfume, recovery, runes, shell_upgrade, shells, wings};
use content::View;
use game_api::{Ctx, ItemUseCall, ItemUseHandler, ItemUsed, PacketError, PlayerKey};
use packets::upgrades::OpenScrollWindow;

/// An upgrade item: its number in the content, and its use.
#[derive(Clone, Copy, Debug)]
pub struct UpgradeItem {
    /// The item's number as the content names it (0: the content has none).
    pub item: fn(View<'_, Reads>) -> u32,
    /// Its use.
    pub handler: ItemUseHandler,
}

/// The upgrade items, tried in order.
pub const ITEMS: &[UpgradeItem] = &[
    UpgradeItem {
        item: |view| view.upgrade_rules().perfume().item,
        handler: perfume::use_perfume,
    },
    UpgradeItem {
        item: |view| view.cellons().costs().eraser,
        handler: cellons::erase,
    },
    UpgradeItem {
        item: |view| view.shells().rules().identify.pearl,
        handler: shells::use_pearl,
    },
    UpgradeItem {
        item: |view| view.shells().rules().apply.eraser,
        handler: shells::erase,
    },
    UpgradeItem {
        item: |view| view.shells().rules().upgrade_items.solvent,
        handler: shell_upgrade::use_solvent,
    },
    UpgradeItem {
        item: |view| view.shells().rules().upgrade_items.purifier,
        handler: shell_upgrade::use_purifier,
    },
    UpgradeItem {
        item: |view| view.shells().rules().upgrade_modes.premium.scroll,
        handler: shell_upgrade::use_scroll,
    },
    UpgradeItem {
        item: |view| view.shells().rules().upgrade_modes.powerful.scroll,
        handler: shell_upgrade::use_scroll,
    },
    UpgradeItem {
        item: |view| view.shells().rules().upgrade_modes.divine.scroll,
        handler: shell_upgrade::use_scroll,
    },
    UpgradeItem {
        item: |view| view.runes().carving().scrolls.anvil,
        handler: runes::use_anvil,
    },
    UpgradeItem {
        item: |view| view.runes().carving().scrolls.hammer,
        handler: runes::use_hammer,
    },
    UpgradeItem {
        item: |view| view.runes().carving().scrolls.solvent,
        handler: runes::use_solvent,
    },
    UpgradeItem {
        item: |view| view.specialists().cards().sigil.item,
        handler: cards::use_sigil,
    },
    // The protection scrolls open their own windows (council P7B U4): the client then sends the `up_gr` of the
    // window, gated by the scroll (`route::Gate::Item`).
    UpgradeItem {
        item: |view| view.upgrade_rules().protection().scroll,
        handler: |ctx, player, _| open_window(ctx, player, OpenScrollWindow::EQUIPMENT),
    },
    UpgradeItem {
        item: |view| view.upgrade_rules().protection().gold_scroll.item,
        handler: |ctx, player, _| open_window(ctx, player, OpenScrollWindow::EQUIPMENT_GOLD),
    },
    UpgradeItem {
        item: |view| view.upgrade_rules().protection().release,
        handler: recovery::release,
    },
    UpgradeItem {
        item: |view| view.tattoos().costs().change.protection,
        handler: |ctx, player, _| open_window(ctx, player, OpenScrollWindow::TATTOO),
    },
];

/// Sends the window of a scroll used from the inventory (`guri 12 1 <character> <window> 0`); the scroll is kept (the
/// attempt from the window spends it).
///
/// Source: reference server, the upgrade item handler (a scroll's effect value sent as `guri 12`).
///
/// # Errors
/// Never: `Result` for the handler's type.
pub fn open_window(ctx: &mut Ctx<'_>, player: PlayerKey, window: u16) -> Result<ItemUsed, PacketError> {
    if let Some(character) = ctx.player(player).map(game_api::Player::character) {
        ctx.send(
            player,
            &OpenScrollWindow {
                kind: 12,
                argument: 1,
                character: character.get(),
                window,
                mode: 0,
            },
        );
    }
    Ok(ItemUsed::Kept)
}

/// The window of a specialist card's protection scroll: the card upgrade rows name their scrolls by range, and the
/// client has a window for each of the three ranges (lower, higher, dragon): the first set of scrolls of the rows (in
/// upgrade order) opens the lower window, the second the higher, every later one the dragon window. `None`: no row
/// names the item.
///
/// Source: reference server, the scrolls' effect values (lower 1363 and its limited copy 27, higher 1364 and its copy
/// 28, dragon 100) and its card upgrade rows (the lower scrolls to +10, the higher to +15, the dragon above, D138).
#[must_use]
pub fn card_scroll_window(view: View<'_, Reads>, item: ids::ItemVnum) -> Option<u16> {
    let mut sets = 0;
    let mut last: &[u32] = &[];
    for step in &view.specialists().cards().upgrade {
        if step.scrolls.is_empty() {
            continue;
        }
        if step.scrolls.as_slice() != last {
            sets += 1;
            last = &step.scrolls;
        }
        if step.scrolls.contains(&item.get()) {
            return Some(match sets {
                1 => OpenScrollWindow::SPECIALIST_LOWER,
                2 => OpenScrollWindow::SPECIALIST_HIGHER,
                _ => OpenScrollWindow::SPECIALIST_DRAGON,
            });
        }
    }
    None
}

/// The card items the specialist tables list by row (task 7.7): the free scrolls, the dragon gems, the wings look
/// items; the handler of `item`'s row, if any.
fn card_item(view: View<'_, Reads>, item: ids::ItemVnum) -> Option<ItemUseHandler> {
    let cards = view.specialists().cards();
    if cards.free_scroll.iter().any(|row| row.item == item.get()) {
        Some(cards::open_free)
    } else if cards.gem_element(item).is_some() {
        Some(wings::use_gem)
    } else if cards.wings_item(item).is_some() {
        Some(wings::use_look)
    } else if recovery::is_revival(view, item) {
        Some(recovery::revive)
    } else {
        None
    }
}

/// `u_i` of an item of the shared key: the row whose item it is; none: the item has no use here (nothing happens, as
/// the reference's general handler for a number it does not know).
///
/// # Errors
/// [`PacketError::NotNow`] for an item of no row; the row's own.
pub fn use_item(ctx: &mut Ctx<'_>, player: PlayerKey, call: ItemUseCall<'_>) -> Result<ItemUsed, PacketError> {
    let view = ctx.view::<Reads>();
    let row = ITEMS.iter().find(|row| {
        let item = (row.item)(view);
        item != 0 && item == call.vnum.get()
    });
    match row {
        Some(row) => (row.handler)(ctx, player, call),
        // The carving scrolls are lists (the limited copies first).
        None if runes::is_scroll(view, call.vnum.get()) => runes::use_scroll(ctx, player, call),
        None => match card_item(view, call.vnum) {
            Some(handler) => handler(ctx, player, call),
            None => match card_scroll_window(view, call.vnum) {
                Some(window) => open_window(ctx, player, window),
                None => Err(PacketError::NotNow),
            },
        },
    }
}
