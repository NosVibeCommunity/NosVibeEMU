//! The upgrade items' uses (D134, D146–D149): the items of the upgrade tables share the content's use key (kind
//! `special`, effect 0, as the reference's general item handler, which tells them apart by number), so the upgrades
//! system registers that key once and finds the item in its own table. Each row names how to read its item number from
//! the content. Tasks 7.6 and 7.7 add their items (pearls, erasers, solvents, the anvil and hammer, wings, sigils) as
//! rows.

use crate::{Reads, cellons, perfume};
use content::View;
use game_api::{Ctx, ItemUseCall, ItemUseHandler, ItemUsed, PacketError, PlayerKey};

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
];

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
        None => Err(PacketError::NotNow),
    }
}
