//! [`Mate`]: a team member standing on its owner's map instance, one row of its instance's mates table
//! (`docs/spec/companions/entities.md` §2, D117).
//!
//! Small on purpose (budget `mate_entity_bytes`): it names its owner and its record ([`crate::Companion`]) and
//! copies nothing saved (level, experience, loyalty, HP, MP live in the record only). What it adds is what only a
//! companion on a map has: its client ID, cell and direction, whether it sits, its running buffs, its stat sheet
//! (boxed, `None` until the stats system builds it: task 6.5) and its fighting times ([`MateFight`], task 6.6).

use crate::companions::CompanionRef;
use crate::effects::Effects;
use crate::entity::ClientId;
use crate::player::PlayerKey;
use crate::time::GameTime;
use content::CellPos;
use rules::stats::StatSheet;

/// A mate's fighting times (task 6.6, `docs/spec/companions/combat.md`): never saved, held by the recorder.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct MateFight {
    /// When it last took damage (it regenerates only some time after: `[regeneration] after_damage_ms`).
    pub hurt_at: Option<GameTime>,
    /// When it last attacked (it regenerates only some time after: `[regeneration] after_skill_ms`).
    pub attacked_at: Option<GameTime>,
    /// Its basic attack may not be ordered again before this.
    pub basic_ready: GameTime,
    /// Its monster's skill (ordered by `suctl` by its rate) may not be used again before this.
    pub skill_ready: GameTime,
    /// When it next regenerates (while alive and below its maxima).
    pub regen_at: GameTime,
}

/// A team member to put on its owner's map instance ([`crate::World::spawn_mate`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NewMate {
    /// Its owner: on the same instance.
    pub owner: PlayerKey,
    /// Its record on the owner.
    pub companion: CompanionRef,
    /// Where it stands (checked by the caller).
    pub cell: CellPos,
    /// The direction it faces.
    pub direction: u8,
}

/// A team member on a map instance. Its cell changes only through [`crate::World::move_mate`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mate {
    owner: PlayerKey,
    companion: CompanionRef,
    client_id: ClientId,
    cell: CellPos,
    /// The direction it faces.
    pub direction: u8,
    /// Whether it sits (`rest 2`).
    pub sitting: bool,
    /// Its running buffs: the buffs system's; `None` while none runs.
    pub effects: Option<Box<Effects>>,
    /// Its stat sheet: the stats system's (task 6.5); `None` until built.
    pub sheet: Option<Box<StatSheet>>,
    /// Its fighting times (task 6.6).
    pub fight: MateFight,
}

impl Mate {
    pub(crate) const fn new(new: NewMate, client_id: ClientId) -> Self {
        Self {
            owner: new.owner,
            companion: new.companion,
            client_id,
            cell: new.cell,
            direction: new.direction,
            sitting: false,
            effects: None,
            sheet: None,
            fight: MateFight {
                hurt_at: None,
                attacked_at: None,
                basic_ready: GameTime::ZERO,
                skill_ready: GameTime::ZERO,
                regen_at: GameTime::ZERO,
            },
        }
    }

    /// A mate as a recording holds it ([`crate::World::restore_mate`]): `new` with its client ID, then its state.
    #[must_use]
    pub fn restored(
        new: NewMate,
        client_id: ClientId,
        sitting: bool,
        effects: Option<Box<Effects>>,
        fight: MateFight,
    ) -> Self {
        Self {
            sitting,
            effects,
            fight,
            ..Self::new(new, client_id)
        }
    }

    /// Its owner.
    #[must_use]
    pub const fn owner(&self) -> PlayerKey {
        self.owner
    }

    /// Its record on the owner ([`crate::Player::companions`]).
    #[must_use]
    pub const fn companion(&self) -> CompanionRef {
        self.companion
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

    /// The bytes it holds on the heap: its buffs and its sheet.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.effects
            .as_ref()
            .map_or(0, |effects| size_of::<Effects>() + effects.heap_bytes())
            + self
                .sheet
                .as_ref()
                .map_or(0, |sheet| size_of::<StatSheet>() + sheet.heap_bytes())
    }
}
