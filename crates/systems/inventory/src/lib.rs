//! Inventory and equipment (task 4.5, `docs/spec/items/inventory.md`, `equipment.md` and `packets.md`).
//!
//! - [`listing`]: what the client is shown: `exts` and one `inv` per pocket at world entry, `equip` at every map join
//!   and after every change of what is worn, one slot's `ivn` after every change of it.
//! - [`equip`]: `wear` and `remove`: the equip rules (one pure function, ported from the reference server's equip
//!   handler), the bind question, take off into the item's pocket; the events [`game_api::Event::Equipped`] and
//!   [`game_api::Event::TakenOff`], which presence (the new look to the map) and the stats system follow.
//! - [`moves`]: `mvi` (move, swap, split, merge within a pocket) and `mve` (between the equipment, specialist and
//!   costume pockets).
//! - [`destroy`]: `b_i`, after the client's two questions.
//! - [`pickup`]: `get`: an item or gold from the ground into the pocket (task 5.8, `docs/spec/items/inventory.md` §6).
//! - [`info`]: `eqinfo` answered with the item's `e_info` form, or `slinfo` for a specialist card.
//! - [`commands`]: the game masters' item commands (`$item`, `$shell`, `$runes`, `$cellon`, `$tattoo`), with
//!   `rules::items::rarity`'s bonus roll (`docs/spec/items/commands.md`).
//!
//! Live state is the player's `game_api::items::Inventory` (instances hold definition numbers only); every rule reads
//! the item's definition at use (`ItemStats`, `ItemAttributes`, and the rune table for `e_info`). An item whose
//! definition was removed is **inert** (D67): it is still listed, moved, taken off and destroyed, but cannot be worn,
//! and its `eqinfo` answers nothing. **No allocation on the hot paths once warm** (`wear` with a swap, `remove`,
//! `mvi`, `mve`): entries are `Copy` values on the stack and every packet goes through the context's buffers; only a
//! new item (a split), a binding and the item events they log allocate.

pub mod commands;
pub mod destroy;
pub mod equip;
pub mod info;
pub mod listing;
pub mod messages;
pub mod moves;
pub mod partner;
pub mod pickup;
pub mod usage;

use game_api::{MapJoinSlot, Registrar, WorldEntrySlot};

/// The system's name in the registry.
pub const NAME: &str = "inventory";

content::declare_reads!(
    /// What the inventory reads, every part at use (`docs/plan/phase-4.md`, the reload table): it keeps nothing
    /// derived from content. A changed definition shows in the next packet that reads it (`e_info`, the next `inv`);
    /// what the stat sheet derives is the stats system's to reconcile.
    pub struct Reads {
        ItemStats: ReadAtUse,       // the equip rules, the `e_info` values
        ItemAttributes: ReadAtUse,  // pockets, stack sizes, durations and uses, the price `e_info` shows
        Runes: ReadAtUse,           // the BCard and values of a rune line in `e_info`; what `item.runes` carves
        Shells: ReadAtUse,          // what `item.shell` draws and accepts
        Cellons: ReadAtUse,         // what `item.cellon` accepts
        Tattoos: ReadAtUse,         // which skills `player.tattoo` gives
        Progression: ReadAtUse,     // the ground's owner-only time and the gold item (`get`)
        Texts: ReadAtUse,           // an item's name in the "acquired" line of `get`
        SocialRules: ReadAtUse,     // a grouped owner's time on the ground (`get`, D161)
        Skills: ReadAtUse,          // a specialist card's skills in `slinfo`
        SpecialistRules: ReadAtUse, // a card's free points, levels and experience need in `slinfo`
        Monsters: ReadAtUse,        // a partner's attack kind (its equipment rules)
        CompanionRules: ReadAtUse,  // the partner weapons and armours, the heroic level
        WorldSettings: ReadAtUse,   // the full potions (`[[full_potion]]`)
        BazaarRules: ReadAtUse,     // the medal items (`[[medal]]`), used through their tier's effect (`u_i`)
    }
);

/// Registers the inventory: what it reads, its world entry and map join slots and its packets.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();

    r.world_entry(WorldEntrySlot::InventoryExtensions, listing::send_sizes);
    r.world_entry(WorldEntrySlot::Inventory, listing::send_pockets);
    r.map_join(MapJoinSlot::Equipment, listing::send_equipment);

    r.packet("wear", equip::wear);
    r.packet("remove", equip::take_off);
    r.packet("wear_pc", partner::wear_card);
    r.packet("mvi", moves::move_item);
    r.packet("mve", moves::move_between_pockets);
    r.packet("b_i", destroy::destroy);
    r.packet("eqinfo", info::item_info);
    r.item_info(info::info_text);
    r.packet("get", pickup::pick_up);
    r.packet("u_i", usage::use_item);
    r.item_use(ids::ItemKind::Potion, 0, usage::potion);

    r.on(game_api::EventKind::ItemChanged, info::on_card_changed);
    r.on(game_api::EventKind::PocketSlotChanged, listing::on_slot_changed);

    commands::register(r);
}
