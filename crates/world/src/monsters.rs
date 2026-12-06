//! [`Monster`]: a monster standing on a map instance, one row of its instance's monsters table
//! (`docs/spec/monsters/entities.md` §2).
//!
//! Small on purpose (D81, budget `monster_entity_bytes`): it holds its definition's ID, never the definition, and no
//! stat sheet: monsters of one kind share one ([`crate::MonsterSheets`], D88).

use crate::entity::{ClientId, Entity};
use crate::path::Route;
use crate::time::GameTime;
use content::{CellPos, ContentVersion};
use ids::{MonsterVnum, SkillVnum, SpawnId};

/// What a monster is doing: the AI's state (`docs/spec/monsters/ai.md` §2; `system-monsters` drives it).
///
/// Source: plan (`docs/plan/phase-5.md`, "AI and pathfinding"). A dead monster is no state: it leaves its table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum AiState {
    /// Standing or wandering around its spawn.
    #[default]
    Idle,
    /// Following a target out of its reach.
    Chasing {
        /// Whom.
        target: Entity,
        /// When it gives up unless its attention is refreshed (a hit taken, the target in reach).
        until: GameTime,
    },
    /// In reach of its target, attacking it.
    Attacking {
        /// Whom.
        target: Entity,
        /// When it gives up unless its attention is refreshed.
        until: GameTime,
    },
    /// Walking back to its spawn cell.
    Returning {
        /// Batches that did not move it, in a row; past the limit it stands where it is.
        blocked: u8,
    },
}

/// A monster's AI fields together: what a recording keeps of them ([`Monster::restored`], [`Monster::ai_fields`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ai {
    /// Its state.
    pub state: AiState,
    /// When it next thinks.
    pub next_think: GameTime,
    /// When its next attack may start.
    pub next_attack: GameTime,
    /// The path it walks.
    pub route: Route,
}

/// A skill a monster is casting (`docs/spec/combat/hits.md` §4): it lands on its AI's target, or on itself, when its
/// cast time is over. Eight bytes, so the monster's row keeps its budget (`docs/spec/toolkit/budgets.md`): the time
/// it lands is kept in tenths of a second of game time (13 years), rounded up.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MonsterCast {
    /// The skill.
    pub skill: SkillVnum,
    /// Whether it is aimed at the monster itself (else at its target).
    pub on_self: bool,
    ends: u32,
}

impl MonsterCast {
    /// A cast of `skill` that lands at `ends` (the next tenth of a second at or after it).
    #[must_use]
    pub fn new(skill: SkillVnum, on_self: bool, ends: GameTime) -> Self {
        let tenths = ends.as_millis().div_ceil(100);
        Self {
            skill,
            on_self,
            ends: u32::try_from(tenths).unwrap_or(u32::MAX),
        }
    }

    /// When it lands.
    #[must_use]
    pub fn ends(self) -> GameTime {
        GameTime::from_millis(u64::from(self.ends) * 100)
    }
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
    /// When its next attack may start (its basic attack's rhythm).
    pub next_attack: GameTime,
    /// The path it walks: the first steps and where it ends.
    pub route: Route,
    /// The content version whose maxima of its kind its HP and MP are a share of: the one it came to life or was last
    /// rescaled under (a definition reload rescales only the monsters of an earlier one: `entities.md` §7).
    pub maxima_version: ContentVersion,
    /// When its skills may be used again: one ready time for all of them, set by the last skill it used
    /// (`docs/spec/combat/hits.md` §4; the combat system's).
    pub skills_ready: GameTime,
    /// The skill it is casting, aimed at its target or itself: it lands when its cast time is over, on the combat
    /// system's tick (`hits.md` §4; the combat system's).
    pub cast: Option<MonsterCast>,
    /// When its MP may next regenerate, in tenths of a second of game time ([`Monster::mp_regen_at`]).
    mp_regen_at: u32,
}

impl AiState {
    /// The target of a monster that chases or attacks.
    #[must_use]
    pub const fn target(self) -> Option<Entity> {
        match self {
            Self::Chasing { target, .. } | Self::Attacking { target, .. } => Some(target),
            Self::Idle | Self::Returning { .. } => None,
        }
    }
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
            next_attack: now,
            route: Route::NONE,
            maxima_version: ContentVersion::FIRST,
            skills_ready: GameTime::ZERO,
            cast: None,
            mp_regen_at: 0,
        }
    }

    /// A monster as a recording holds it: `new` with its spawn cell as `new.cell`, then where it stands now and its
    /// AI's state ([`crate::World::restore_monster`]).
    #[must_use]
    pub const fn restored(new: NewMonster, client_id: ClientId, cell: CellPos, ai: Ai) -> Self {
        let mut monster = Self::new(new, client_id, ai.next_think);
        monster.cell = cell;
        monster.ai = ai.state;
        monster.next_attack = ai.next_attack;
        monster.route = ai.route;
        monster
    }

    /// Its AI's fields, as a recording keeps them.
    #[must_use]
    pub const fn ai_fields(&self) -> Ai {
        Ai {
            state: self.ai,
            next_think: self.next_think,
            next_attack: self.next_attack,
            route: self.route,
        }
    }

    /// When its MP may next regenerate (`docs/spec/combat/hits.md` §4; the combat system's).
    #[must_use]
    pub fn mp_regen_at(&self) -> GameTime {
        GameTime::from_millis(u64::from(self.mp_regen_at) * 100)
    }

    /// Sets when its MP may next regenerate (kept in tenths of a second, rounded up, so the row keeps its budget).
    pub fn set_mp_regen_at(&mut self, at: GameTime) {
        self.mp_regen_at = u32::try_from(at.as_millis().div_ceil(100)).unwrap_or(u32::MAX);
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
