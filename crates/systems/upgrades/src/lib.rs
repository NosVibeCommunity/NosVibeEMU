//! The upgrades (tasks 7.5–7.7, `docs/spec/upgrades/`; decisions D138, D139, D141–D149).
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
//! - [`shells`]: identifying a shell (`guri 204`), putting it on an item, the magic eraser. [`shell_upgrade`]: the
//!   shell upgrade (`up_gr 104`, `req_info 14`, the scrolls, solvent and purifier). [`runes`]: rune carving
//!   (`up_gr 83`, `84`, `86`, `91`, the anvil, hammer and solvent). [`tattoos`]: learning, upgrading, removing and
//!   changing tattoos (`up_gr 81`, `82`, `85`, `tchange`).
//! - [`cards`]: the specialist card upgrade +1 to +20 (`up_gr 9`, `25`, `26`, `90`), the free scrolls (`35`, `38`,
//!   `42`) and the sigil; a destroyed card stays as `specialist.destroyed` (D138). [`perfection`]: `up_gr 41`.
//!   [`wings`]: the wings items, the look items and the dragon gems (D139).
//! - [`items`]: the upgrade items' `u_i`, by item number.
//!
//! Every attempt is a durable action (D141): its outcome is applied to the world, the answer held until the save that
//! holds it is stored. Live state keeps nothing derived from content: every table is read at use.

pub mod amulet;
pub mod attempt;
pub mod cards;
pub mod cellons;
pub mod conversion;
pub mod equipment;
pub mod items;
pub mod messages;
pub mod perfection;
pub mod perfume;
pub mod rarity;
pub mod recovery;
pub mod route;
pub mod runes;
pub mod shell_upgrade;
pub mod shells;
pub mod sum;
pub mod tattoos;
pub mod wings;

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
        Shells: ReadAtUse, // identification, application, the shell upgrade, the shell items, the shell amulets' draws
        Runes: ReadAtUse,  // the carving steps, scrolls and tools, the rune lines drawn
        Tattoos: ReadAtUse, // the designs, learning, the upgrade steps, the change scrolls
        Skills: ReadAtUse, // a tattoo skill's name
        SpecialistRules: ReadAtUse, // the card upgrade, free scrolls, sigil, perfection, wings items and looks, gems
        Texts: ReadAtUse,  // an item's name in the messages
    }
);

/// Registers the upgrades: `up_gr`, the upgrade items' and shells' `u_i`, the perfume's `guri 205`, the rainbow pearl's
/// `guri 204`, `req_info` (kind 14) and `tchange`.
pub fn register(r: &mut Registrar<'_>) {
    r.reads::<Reads>();
    r.packet("up_gr", route::request);
    r.item_use(ids::ItemKind::Special, 0, items::use_item);
    r.item_use(ids::ItemKind::Upgrade, 0, items::use_item);
    r.item_use(ids::ItemKind::Shell, 0, shells::use_shell);
    r.item_use(ids::ItemKind::Special, wings::WINGS_EFFECT, wings::use_wings);
    r.guri(guri_kind::PERFUME, perfume::apply);
    r.guri(guri_kind::PEARL, shells::identify);
    r.packet("req_info", shell_upgrade::info);
    r.packet("tchange", tattoos::change);
}
