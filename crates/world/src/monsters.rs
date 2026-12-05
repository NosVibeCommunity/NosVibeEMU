//! [`Monster`]: a monster standing on a map instance, one row of its instance's monsters table
//! (`docs/spec/monsters/entities.md` §2).
//!
//! Small on purpose (D81, budget `monster_entity_bytes`): it holds its definition's ID, never the definition, and no
//! stat sheet: monsters of one kind share one ([`crate::MonsterSheets`], D88).

use crate::entity::{ClientId, Entity};
use crate::time::GameTime;
use content::CellPos;
use ids::{MonsterVnum, SpawnId};

/// What a monster is doing: the AI's state (task 5.3 drives it; a monster only stands here until then).
///
/// Source: plan (`docs/plan/phase-5.md`, "AI and pathfinding").
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiState {
    /// Standing or wandering around its spawn.
    #[default]
    Idle,
    /// Following a target.
    Chasing {
        /// Whom.
        target: Entity,
    },
    /// In reach of its target, attacking it.
    Attacking {
        /// Whom.
        target: Entity,
    },
    /// Walking back to its spawn cell.
    Returning {
        /// Steps blocked in a row on the way.
        blocked: u8,
    },
}

/// A monster to put on a map instance ([`crate::World::spawn_monster`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewMonster {
    /// Its definition.
    pub vnum: MonsterVnum,
    /// The placement it stands for; `None` for a monster that never respawns (a game master's).
    pub spawn: Option<SpawnId>,
    /// Where it appears, which is also the cell it returns to.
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

/// A monster of a map instance. Its cell changes only through [`crate::World::move_monster`], so the spatial index
/// stays right; the rest is the systems' to change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Monster {
    /// Its definition.
    pub vnum: MonsterVnum,
    spawn: Option<SpawnId>,
    client_id: ClientId,
    cell: CellPos,
    /// The cell it came to life on and returns to.
    pub spawn_cell: CellPos,
    /// The direction it faces.
    pub direction: u8,
    /// Whether it walks around its spawn.
    pub moves: bool,
    /// Hit points.
    pub hp: u32,
    /// Mana points.
    pub mp: u32,
    /// What it is doing.
    pub ai: AiState,
    /// When its AI next thinks.
    pub next_think: GameTime,
}

impl Monster {
    pub(crate) const fn new(new: NewMonster, client_id: ClientId, now: GameTime) -> Self {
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
            ai: AiState::Idle,
            next_think: now,
        }
    }

    /// A monster as a recording holds it: `new` with its spawn cell as `new.cell`, then where it stands now and its
    /// AI's state ([`crate::World::restore_monster`]).
    #[must_use]
    pub const fn restored(
        new: NewMonster,
        client_id: ClientId,
        cell: CellPos,
        ai: AiState,
        next_think: GameTime,
    ) -> Self {
        let mut monster = Self::new(new, client_id, next_think);
        monster.cell = cell;
        monster.ai = ai;
        monster
    }

    /// The placement it stands for; `None` when it never respawns.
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
