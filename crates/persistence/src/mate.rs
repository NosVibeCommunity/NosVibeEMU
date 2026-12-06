//! Companions as stored (`docs/spec/companions/entities.md` §6, migration 0005): one `mates` row per pet or partner a
//! character owns, written inside the character's versioned save like its items.

use crate::error::RepoError;
use ids::MonsterVnum;
use std::collections::BTreeSet;

/// Whether a companion is a partner or a pet: the `kind` column, the game's codes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum MateKind {
    /// `0`.
    Partner,
    /// `1`.
    Pet,
}

impl MateKind {
    /// The `kind` column.
    #[must_use]
    pub const fn code(self) -> i16 {
        match self {
            Self::Partner => 0,
            Self::Pet => 1,
        }
    }

    /// The kind of a `kind` column.
    #[must_use]
    pub const fn from_code(code: i16) -> Option<Self> {
        match code {
            0 => Some(Self::Partner),
            1 => Some(Self::Pet),
            _ => None,
        }
    }

    /// How many slots of the kind the schema has: partners 0 to 31, pets 0 to 89.
    #[must_use]
    pub const fn slots(self) -> u8 {
        match self {
            Self::Partner => 32,
            Self::Pet => 90,
        }
    }
}

/// The longest companion name the schema takes, in characters.
pub const MATE_NAME_MAX: usize = 30;

/// A stored companion.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredMate {
    /// Partner or pet.
    pub kind: MateKind,
    /// Its slot among its kind.
    pub slot: u8,
    /// Its monster.
    pub vnum: MonsterVnum,
    /// Its level, from 1.
    pub level: u8,
    /// Experience towards its next level.
    pub xp: u64,
    /// Loyalty.
    pub loyalty: u16,
    /// Hit points.
    pub hp: u32,
    /// Mana points.
    pub mp: u32,
    /// The name its owner gave it; `None`: its monster's.
    pub name: Option<String>,
    /// In its owner's team.
    pub in_team: bool,
    /// The look it wears instead of its own, 0 for none.
    pub skin: u16,
}

/// Checks that companions fit their columns: slots within their kind's, one per slot, levels from 1, experience as a
/// `bigint`, names of 1 to [`MATE_NAME_MAX`] characters, at most one of each kind in the team.
pub(crate) fn check_mates(mates: &[StoredMate]) -> Result<(), RepoError> {
    let mut slots = BTreeSet::new();
    let mut team = BTreeSet::new();
    for mate in mates {
        if mate.slot >= mate.kind.slots() || !slots.insert((mate.kind, mate.slot)) {
            return Err(RepoError::Unstorable { column: "mates.slot" });
        }
        if mate.level == 0 {
            return Err(RepoError::Unstorable { column: "mates.level" });
        }
        if i64::try_from(mate.xp).is_err() {
            return Err(RepoError::Unstorable { column: "mates.xp" });
        }
        if mate
            .name
            .as_ref()
            .is_some_and(|name| name.is_empty() || name.chars().count() > MATE_NAME_MAX)
        {
            return Err(RepoError::Unstorable { column: "mates.name" });
        }
        if mate.in_team && !team.insert(mate.kind) {
            return Err(RepoError::Unstorable {
                column: "mates.in_team",
            });
        }
    }
    Ok(())
}
