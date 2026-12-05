//! Items in the world (`docs/spec/items/instances.md`): [`ItemInstance`]s a character owns, its [`Inventory`] of
//! pockets, worn slots and tattoos with the moves between them, the item events waiting to be saved, and the shard's
//! item numbers ([`ItemIds`]). Live state holds definitions by number; the rules that need a definition (stack sizes,
//! pockets, the equip rules) read the content and call these functions with what they read.

mod events;
mod gear;
mod ids;
mod instance;
mod inventory;

pub use events::{ItemEvent, ItemEventKind, PendingEvent};
pub use ids::{ITEM_ID_BLOCK, IdRun, ItemBlock, ItemIds, NoItemId};
pub use instance::{
    CellonLine, ItemInstance, Lines, MAX_EQUIPMENT_UPGRADE, RarityBonus, RuneLine, RuneLines, ShellLine, ShellLines,
    WallTime,
};
pub use inventory::{
    Added, Inventory, ItemPlace, ItemsSnapshot, Merged, MoveError, Moved, POCKET_SLOTS, PlaceError, TATTOO_SLOTS,
    Tattoo,
};
