//! Items: the inventory's lists (`inv`, `ivn`, `exts`), what the client asks of its items (`wear`, `remove`, `mvi`,
//! `mve`, `b_i`, `eqinfo`) and the item information window (`e_info`, `slinfo`).
//!
//! Sources: reference server, its inventory packets and their generators (startup inventory, inventory add and
//! remove), its client packets of the inventory handlers, and its item information packets. The spec is
//! `docs/spec/items/packets.md`.
//!
//! - [`pocket`]: `inv`, `ivn`, `exts` and the entry of one pocket slot.
//! - [`requests`]: the client's packets.
//! - [`info`]: the `e_info` forms and `slinfo`.

pub mod info;
pub mod pocket;
pub mod requests;

pub use info::{
    AmuletInfo, ArmorInfo, CellonEntry, CellonList, CostumeHatInfo, CostumeSuitInfo, FairyInfo, FashionInfo,
    JewelryInfo, Numbers, PartnerCardInfo, RuneEntry, RuneList, ShellEntry, ShellInfo, ShellLines, ShellList,
    SkillList, SpecialistCardInfo, WeaponInfo,
};
pub use pocket::{PocketEntry, PocketList, PocketSizes, PocketSlot};
pub use requests::{DestroyItem, ItemInfoRequest, MoveBetweenPockets, MoveItem, TakeOff, Wear, WearCard};
