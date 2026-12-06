//! [`Transformation`]: a player transformed by its worn specialist card (`docs/spec/specialists/transformation.md`,
//! D107). The specialists system's state; never saved: a login starts untransformed.
//!
//! Every deadline here (the point drain's next tick, the next `sp`) is a time the specialists system's map tick checks,
//! not a timer, like the combat system's: nothing has to be cancelled on death, logout, a map change or a reload, and a
//! recording restores it as data. The bar before transforming and the cooldown after turning back are times on the
//! player's [`crate::Fight`] (`specialist_bar`, `specialist_ready`): they run while no transformation exists.

use crate::time::GameTime;
use ids::{ItemInstanceId, ItemVnum, SkillVnum};

/// The most skills a card's skill set holds: the largest set of the official cards is 22 (cast IDs 0 to 21 of one
/// morph, counted on the full content, 2026-12-06), with room to spare.
pub const CARD_SKILLS: usize = 24;

/// A card's skills while transformed, by cast ID (D111): inline, so transforming allocates nothing beyond the
/// [`Transformation`]'s box. Filled by the combat system's skill set (task 6.3); empty until then.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct CardSkills {
    skills: [Option<SkillVnum>; CARD_SKILLS],
    len: u8,
}

impl CardSkills {
    /// The skills, in the order pushed.
    #[must_use]
    pub fn as_slice(&self) -> &[Option<SkillVnum>] {
        &self.skills[..usize::from(self.len)]
    }

    /// The skills, in the order pushed.
    pub fn iter(&self) -> impl Iterator<Item = SkillVnum> + '_ {
        self.as_slice().iter().flatten().copied()
    }

    /// Adds a skill; whether there was room.
    pub fn push(&mut self, skill: SkillVnum) -> bool {
        let Some(slot) = self.skills.get_mut(usize::from(self.len)) else {
            return false;
        };
        *slot = Some(skill);
        self.len += 1;
        true
    }

    /// Empties it.
    pub fn clear(&mut self) {
        *self = Self::default();
    }

    /// How many it holds.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Whether it holds none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }
}

/// A transformed player's state (see the module documentation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Transformation {
    /// The worn card it transformed with.
    pub card: ItemInstanceId,
    /// The card's definition when it transformed (a reload that changes the worn card is the reconciler's).
    pub vnum: ItemVnum,
    /// The card's item `morph` when it transformed: the look `c_mode` sends and the quick bar it uses (D108, D111).
    pub morph: u16,
    /// When it transformed.
    pub since: GameTime,
    /// The card's skills, taken at transform (D111, task 6.3).
    pub skills: CardSkills,
    /// The card's bar (rage, heat, fuel, ...: D115, task 6.3).
    pub bar: i32,
    /// The point drain's next tick, while it drains (a skill used in the last 15 s); `None` while it does not.
    pub drain_at: Option<GameTime>,
    /// The drain's ticks since the last `sp` it sent (back to 0 at each).
    pub drain_ticks: u32,
}

impl Transformation {
    /// A transformation with `card` (of definition `vnum` and look `morph`) at `now`: no skills yet, the bar empty,
    /// not draining.
    #[must_use]
    pub fn new(card: ItemInstanceId, vnum: ItemVnum, morph: u16, now: GameTime) -> Self {
        Self {
            card,
            vnum,
            morph,
            since: now,
            skills: CardSkills::default(),
            bar: 0,
            drain_at: None,
            drain_ticks: 0,
        }
    }
}
