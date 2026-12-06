//! The upgrades (task 7.5, `docs/spec/upgrades/equipment.md` and `jewels.md`; decisions D141–D147).
//!
//! - [`route`]: `up_gr`, its type table and gates (an NPC's window within reach, or an item held); a busy player is
//!   refused (D141).
//! - [`attempt`]: the shape of every attempt: check, spend ([`attempt::Cost`]), roll ([`attempt::roll`],
//!   [`attempt::draw`]: the shard's generator or `upgrade.force`), apply with its item events, answer through the hold
//!   ([`attempt::Answer`]); refusals at once ([`attempt::refuse`]).
//! - [`equipment`]: the upgrade +1 to +10 (`up_gr 1`, `20`, `43`), normal and heroic tables, the fixed mark and the
//!   reinforcement amulet ([`amulet`]).
//! - [`rarity`]: rarity gambling (`up_gr 7`, `21`) with its question, amulets and scroll; the bonus rolled again by
//!   `rules::items::rarity`.
//! - [`sum`]: the glove and boot sum (`up_gr 8`). [`conversion`]: partner conversion (`up_gr 0`). [`perfume`]: the
//!   perfume's `u_i` and `guri 205`. [`cellons`]: `up_gr 3` and the cellon eraser.
//! - [`items`]: the upgrade items' `u_i`, by item number.
//!
//! Every attempt is a durable action (D141): its outcome is applied to the world, the answer held until the save that
//! holds it is stored. Live state keeps nothing derived from content: every table is read at use.

pub mod amulet;
pub mod attempt;
pub mod cellons;
pub mod conversion;
pub mod equipment;
pub mod items;
pub mod messages;
pub mod perfume;
pub mod rarity;
pub mod route;
pub mod sum;

use game_api::Registrar;
use packets::upgrades::guri_kind;

/// The system's name in the registry.
pub const NAME: &str = "upgrades";

content::declare_reads!(
    /// What the upgrades read, every part at use (`docs/plan/phase-7.md`, the reload table: an attempt reads one
    /// version): nothing derived from content is kept.
    pub struct Reads {
        ItemStats: ReadAtUse, // the item's kind, slot, level, classes, heroic mark, cellon slots, resistances
        ItemAttributes: ReadAtUse, // an amulet's uses; an item's name
        UpgradeRules: ReadAtUse, // the equipment upgrade, rarity, sum, partner conversion, perfume
        Cellons: ReadAtUse,   // the cellon costs, chances, options and the eraser
        Texts: ReadAtUse,     // an item's name in the messages
        Shells: ReadAtUse,    // the shell amulets' draw tables and options
    }
);

/// Registers the upgrades: `up_gr`, the upgrade items' `u_i`, the perfume's `guri 205`.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();
    r.packet("up_gr", route::request);
    r.item_use(ids::ItemKind::Special, 0, items::use_item);
    r.guri(guri_kind::PERFUME, perfume::apply);
}
