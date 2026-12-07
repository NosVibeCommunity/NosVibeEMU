//! NPC shops and crafting (task 7.4, `docs/spec/shops/shops.md` and `crafting.md`; decisions D135–D137).
//!
//! - [`listing`]: `shopping`: a shop's tab (`n_inv`) at an NPC within reach whose dialog has the tab's button; the
//!   window is recorded on the player with the content version it was listed under.
//! - [`buy`]: `buy`: an item row (tax, reputation prices, room, stack limits, equipment charged once) or a skill (the
//!   reference's checks, class points); a listing older than the content is listed again and the buy refused.
//! - [`sell`]: `sell`: an item (only at an open item shop within reach; `max(1, price / 20)`, the gold limit) or a
//!   skill (forgotten, no refund).
//! - [`craft`]: `n_run 14` and producer items open a crafting list (`m_list 2`); `pdtse` answers a recipe's materials
//!   or makes it.
//! - [`price`]: the prices, pure.
//! - [`commands`]: `player.reputation`, `player.dignity`.
//!
//! Every gold change goes through the gold path (`Ctx::change_gold`, D140) and every item change is logged with its
//! source (`npc shop <placement> buy|sell`, `craft <recipe>`); shops and crafting are write-behind (D137), refused
//! while a durable answer is held (`Ctx::busy`). Slots another system lists are told to the inventory
//! (`Event::PocketSlotChanged`), learned skills to combat (`Event::SkillsTaught`).

pub mod buy;
pub mod commands;
pub mod craft;
pub mod family;
pub mod items;
pub mod listing;
pub mod messages;
pub mod price;
pub mod sell;

use game_api::{NpcRun, Registrar};
use ids::ItemKind;
use packets::npcs::run_kind;

/// The system's name in the registry.
pub const NAME: &str = "shops";

content::declare_reads!(
    /// What the shops system reads, every part at use: it keeps no state derived from content but the version a shop
    /// window was listed under (a buy under an older version lists the tab again: D135).
    pub struct Reads {
        Shops: ReadAtUse,          // the rows, their slots and prices; skill shops
        Recipes: ReadAtUse,        // the crafting lists and recipes
        ItemStats: ReadAtUse,      // kinds, slots, heroic marks (equipment charged once, the rarity roll)
        ItemAttributes: ReadAtUse, // prices, flags, pockets, stack sizes, names
        Skills: ReadAtUse,         // a skill's price, class, levels, class points, kind and upgrade
        WorldSettings: ReadAtUse,  // `[economy]`: the tax, the sale divisor
        Texts: ReadAtUse,          // an item's name in the purchase and crafting lines
    }
);

/// The use effect of a producer item (its use opens its crafting list). Source: reference server, the producer
/// item's handler (item type production, effect 100).
pub const PRODUCER_EFFECT: i32 = 100;

/// Registers the shops system: `shopping`, `buy`, `sell`, `pdtse`, the crafting run and producer items, commands.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();

    r.packet("shopping", listing::shopping);
    r.packet("buy", buy::buy);
    r.packet("sell", sell::sell);
    r.packet("pdtse", craft::pdtse);
    r.npc_run(
        run_kind::CRAFTING,
        NpcRun {
            needs_npc: true,
            handler: craft::open_at_npc,
        },
    );
    r.item_use(ItemKind::Production, PRODUCER_EFFECT, craft::open_with_item);

    commands::register(r);
}
