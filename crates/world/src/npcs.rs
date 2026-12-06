//! [`Npc`]: a non-player character standing on a map instance, one row of its instance's NPCs table
//! (`docs/spec/monsters/entities.md` §2). What it says and sells (dialogs, shops) is Phase 9's and Phase 6's; its
//! placement keeps those, read from the content by its spawn.

use crate::entity::ClientId;
use crate::path::Route;
use crate::time::GameTime;
use content::{CellPos, ContentVersion};
use ids::{MonsterVnum, SpawnId};

/// An NPC to put on a map instance ([`crate::World::spawn_npc`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewNpc {
    /// Its definition (NPCs are `monster.dat` definitions).
    pub vnum: MonsterVnum,
    /// The placement it stands for; `None` for one placed by hand.
    pub spawn: Option<SpawnId>,
    /// Where it stands.
    pub cell: CellPos,
    /// The direction it faces.
    pub direction: u8,
    /// Whether it walks around its spawn.
    pub moves: bool,
    /// Its hit points.
    pub hp: u32,
    /// Its mana points.
    pub mp: u32,
}

/// An NPC of a map instance. Its cell changes only through [`crate::World::move_npc`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Npc {
    /// Its definition.
    pub vnum: MonsterVnum,
    spawn: Option<SpawnId>,
    client_id: ClientId,
    cell: CellPos,
    /// The cell it was placed on.
    pub spawn_cell: CellPos,
    /// The direction it faces.
    pub direction: u8,
    /// Whether it walks around its spawn.
    pub moves: bool,
    /// Hit points.
    pub hp: u32,
    /// Mana points.
    pub mp: u32,
    /// When it next thinks about a walk (only one that moves walks).
    pub next_think: GameTime,
    /// The path it walks.
    pub route: Route,
    /// The content version whose maxima of its kind its HP and MP are a share of (as a monster's).
    pub maxima_version: ContentVersion,
}

impl Npc {
    pub(crate) const fn new(new: NewNpc, client_id: ClientId) -> Self {
        Self {
            vnum: new.vnum,
            spawn: new.spawn,
            client_id,
            cell: new.cell,
            spawn_cell: new.cell,
            direction: new.direction,
            moves: new.moves,
            hp: new.hp,
            mp: new.mp,
            next_think: GameTime::ZERO,
            route: Route::NONE,
            maxima_version: ContentVersion::FIRST,
        }
    }

    /// An NPC as a recording holds it: `new` with its spawn cell as `new.cell`, then where it stands now
    /// ([`crate::World::restore_npc`]).
    #[must_use]
    pub const fn restored(new: NewNpc, client_id: ClientId, cell: CellPos, next_think: GameTime, route: Route) -> Self {
        let mut npc = Self::new(new, client_id);
        npc.cell = cell;
        npc.next_think = next_think;
        npc.route = route;
        npc
    }

    /// The placement it stands for.
    #[must_use]
    pub const fn spawn(&self) -> Option<SpawnId> {
        self.spawn
    }

    /// The number the client knows it by.
    #[must_use]
    pub const fn client_id(&self) -> ClientId {
        self.client_id
    }

    /// Its cell.
    #[must_use]
    pub const fn cell(&self) -> CellPos {
        self.cell
    }

    pub(crate) const fn set_cell(&mut self, cell: CellPos) {
        self.cell = cell;
    }
}
