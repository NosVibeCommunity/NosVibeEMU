//! [`GroundItem`]: an item lying on a map instance, one row of its instance's ground table
//! (`docs/spec/monsters/entities.md` §2). The table and its client IDs are here; drops, lifetime and the cap are the
//! rewards system's, pickup the inventory's (`docs/spec/rewards/drops.md`).

use crate::entity::ClientId;
use crate::time::GameTime;
use content::CellPos;
use ids::{CharacterId, ItemVnum, MonsterVnum};

/// An item to put on the ground ([`crate::World::drop_ground_item`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewGroundItem {
    /// The item.
    pub vnum: ItemVnum,
    /// How many (gold: the amount of gold).
    pub amount: u32,
    /// Where it lies.
    pub cell: CellPos,
    /// Who may pick it up first; `None` for anyone.
    pub owner: Option<CharacterId>,
    /// The monster whose death dropped it, if one did (the item event's source at pickup).
    pub dropped_by: Option<MonsterVnum>,
}

/// An item on the ground of a map instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GroundItem {
    /// The item.
    pub vnum: ItemVnum,
    /// How many (gold: the amount of gold).
    pub amount: u32,
    client_id: ClientId,
    cell: CellPos,
    /// Who may pick it up first.
    pub owner: Option<CharacterId>,
    /// The monster whose death dropped it, if one did.
    pub dropped_by: Option<MonsterVnum>,
    /// When it was dropped.
    pub dropped_at: GameTime,
}

impl GroundItem {
    pub(crate) const fn new(new: NewGroundItem, client_id: ClientId, now: GameTime) -> Self {
        Self {
            vnum: new.vnum,
            amount: new.amount,
            client_id,
            cell: new.cell,
            owner: new.owner,
            dropped_by: new.dropped_by,
            dropped_at: now,
        }
    }

    /// An item as a recording holds it ([`crate::World::restore_ground_item`]).
    #[must_use]
    pub const fn restored(new: NewGroundItem, client_id: ClientId, dropped_at: GameTime) -> Self {
        Self::new(new, client_id, dropped_at)
    }

    /// The number the client knows it by.
    #[must_use]
    pub const fn client_id(&self) -> ClientId {
        self.client_id
    }

    /// Where it lies.
    #[must_use]
    pub const fn cell(&self) -> CellPos {
        self.cell
    }
}
