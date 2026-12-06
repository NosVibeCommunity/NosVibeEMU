//! [`HitOutcome`]: what a hit did, for the combat system to apply (`docs/spec/combat/damage.md` §1).

use effects::{Action, Effect};

/// Which side of a hit something belongs to.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Side {
    /// The attacker.
    Attacker,
    /// The target.
    Target,
    /// The skill used (its own effects for this cast).
    Skill,
}

impl Side {
    /// The stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Attacker => "attacker",
            Self::Target => "target",
            Self::Skill => "skill",
        }
    }
}

/// Where a modifier comes from: a side, the layer of that side, and the index of its contribution in that layer
/// ([`super::Layer::contributions`]), or of the skill's effect for [`Side::Skill`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SourceRef {
    /// The side.
    pub side: Side,
    /// The layer (0 for the skill).
    pub layer: u8,
    /// The contribution, or the skill's effect.
    pub index: u16,
}

/// How a hit landed.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Landing {
    /// It missed: no damage.
    Miss,
    /// A normal hit.
    Normal,
    /// A critical hit.
    Crit,
}

impl Landing {
    /// The stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Miss => "miss",
            Self::Normal => "normal",
            Self::Crit => "crit",
        }
    }
}

/// The named intermediate values of a hit (plan §8.3): what later stages, the trace and the lab read.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Values {
    /// The rolled base damage: the character's part and the weapon's after the upgrade lead (`B0` before flat
    /// bonuses).
    pub roll: i32,
    /// The base attack before defence (`G`): after S-%, the +15, attack % and soft damage.
    pub base: i32,
    /// The target's defence (`V`).
    pub defence: i32,
    /// The physical damage (`N`): `max(0, G − V)`, times the crit, less the hidden defence when it is placed there.
    pub physical: i32,
    /// The level correction: the hidden defence subtracted, negative (player → monster), or the monster's level
    /// bonus added, positive (monster → player); 0 otherwise.
    pub level_correction: i32,
    /// The morale difference (`M`).
    pub morale: i32,
    /// The physical damage and morale after the type B factors (`P2`).
    pub physical_after_b: i32,
    /// The element damage (`E`).
    pub element: i32,
    /// The sum before the type A kinds (`T`).
    pub sum: i32,
    /// After the type A kinds.
    pub total: i32,
}

/// An effect of a proc that fired, or a card the hit applies: the combat and buff systems carry it out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Fired {
    /// Whose effect it is (its holder): the attacker's on attack, the target's on defence, the skill's.
    pub source: SourceRef,
    /// What to do.
    pub action: Action,
    /// The effect, for its numbers (card, amount, ...).
    pub effect: Effect,
    /// Its amount, resolved with its holder's level.
    pub amount: i32,
}

/// The most actions one hit returns; more are counted in [`Actions::dropped`].
pub const MAX_ACTIONS: usize = 16;

/// The actions a hit causes, in the order they fired (attacker's, then the skill's, then the target's): a fixed
/// list, so a hit allocates nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Actions {
    items: [Option<Fired>; MAX_ACTIONS],
    len: u8,
    dropped: u8,
}

impl Default for Actions {
    fn default() -> Self {
        Self {
            items: [None; MAX_ACTIONS],
            len: 0,
            dropped: 0,
        }
    }
}

impl Actions {
    /// Adds an action; past [`MAX_ACTIONS`] it is counted, not kept.
    pub fn push(&mut self, fired: Fired) {
        match self.items.get_mut(usize::from(self.len)) {
            Some(slot) => {
                *slot = Some(fired);
                self.len += 1;
            }
            None => self.dropped = self.dropped.saturating_add(1),
        }
    }

    /// The actions, in order.
    pub fn iter(&self) -> impl Iterator<Item = &Fired> {
        self.items.iter().flatten()
    }

    /// How many are kept.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len as usize
    }

    /// Whether none fired.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// How many fired beyond [`MAX_ACTIONS`].
    #[must_use]
    pub const fn dropped(&self) -> u8 {
        self.dropped
    }
}

/// What a hit did.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct HitOutcome {
    /// How it landed.
    pub landing: Landing,
    /// The number the client shows (`su`).
    pub damage: i32,
    /// What the target's HP loses: the damage, except in PvP when the halving is not shown (`pvp.display`).
    pub hp_loss: i32,
    /// The named intermediates.
    pub values: Values,
    /// The procs that fired and the cards to apply.
    pub actions: Actions,
}

impl HitOutcome {
    /// The `su` hit mode (reference server, `su` hit modes): 0 a hit, 1 a miss, 3 a crit; in an area skill 5 a hit,
    /// 4 a miss, 6 a crit.
    #[must_use]
    pub const fn hit_mode(&self, area: bool) -> i8 {
        match (self.landing, area) {
            (Landing::Normal, false) => 0,
            (Landing::Miss, false) => 1,
            (Landing::Crit, false) => 3,
            (Landing::Miss, true) => 4,
            (Landing::Normal, true) => 5,
            (Landing::Crit, true) => 6,
        }
    }
}
