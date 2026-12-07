//! Items in the world (`docs/spec/items/instances.md`): [`ItemInstance`]s a character owns, its [`Inventory`] of
//! pockets, worn slots and tattoos with the moves between them, the item events waiting to be saved, and the shard's
//! item numbers ([`ItemIds`]). Live state holds definitions by number; the rules that need a definition (stack sizes,
//! pockets, the equip rules) read the content and call these functions with what they read.

mod events;
mod gear;
pub use gear::MateGear;
mod ids;
mod instance;
mod inventory;
pub mod text;
pub use text::{item_of_text, item_text};

pub use events::{ItemEvent, ItemEventKind, PendingEvent};
pub use ids::{ITEM_ID_BLOCK, IdRun, ItemBlock, ItemIds, NoItemId};
pub use instance::{
    CellonLine, ItemInstance, Lines, MAX_AGILITY, MAX_EQUIPMENT_UPGRADE, MAX_SPECIALIST_LEVEL, MIN_SPECIALIST_LEVEL,
    PARTNER_SKILL_SLOTS, PartnerProgress, PartnerSkill, Perfection, PerfectionKind, PointKind, RarityBonus, RuneLine,
    RuneLines, ShellLine, ShellLines, SpecialistProgress, WallTime,
};
pub use inventory::{
    Added, Inventory, ItemPlace, ItemsSnapshot, Merged, MoveError, Moved, POCKET_SLOTS, PlaceError, TATTOO_SLOTS,
    Tattoo,
};
