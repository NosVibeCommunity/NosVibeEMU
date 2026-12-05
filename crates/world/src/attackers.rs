//! [`Attackers`]: whom a monster remembers as its targets (`docs/spec/monsters/ai.md` §3): a bounded list kept in its
//! instance's pool, so an idle monster's row stays small and an engaged one allocates nothing once the pool is warm.

use crate::entity::Entity;
use crate::player::PlayerKey;
use crate::slab::SlabKey;
use crate::time::GameTime;

/// How many attackers a monster remembers: a ninth one takes the place of the one seen longest ago.
///
/// Source: ours (council P5A): the reference server keeps every attacker in an unbounded set; eight cover a group of
/// players and their companions while the list stays allocation-free.
pub const ATTACKERS: usize = 8;

/// One remembered attacker: who, and when it last hit (or was noticed, or was in reach).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attacker {
    /// Who.
    pub entity: Entity,
    /// When it was last seen to fight the monster: its attention runs from then.
    pub last: GameTime,
}

/// A free place of the list.
const EMPTY: Attacker = Attacker {
    entity: Entity::Player(PlayerKey(SlabKey::new(u32::MAX, u32::MAX))),
    last: GameTime::ZERO,
};

/// A monster's attackers, in the order first seen; at most [`ATTACKERS`], each entity once.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attackers {
    list: [Attacker; ATTACKERS],
    len: u8,
}

impl Default for Attackers {
    fn default() -> Self {
        Self {
            list: [EMPTY; ATTACKERS],
            len: 0,
        }
    }
}

impl Attackers {
    /// The attackers, in the order first seen.
    #[must_use]
    pub fn as_slice(&self) -> &[Attacker] {
        self.list.get(..usize::from(self.len)).unwrap_or_default()
    }

    /// Whether it holds none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Notes `entity` at `at`: its time is refreshed when it is listed; else it is added at the end, taking the place
    /// of the one seen longest ago when the list is full (the first listed among equals).
    pub fn note(&mut self, entity: Entity, at: GameTime) {
        let len = usize::from(self.len);
        if let Some(known) = self.list.iter_mut().take(len).find(|known| known.entity == entity) {
            known.last = known.last.max(at);
            return;
        }
        let new = Attacker { entity, last: at };
        if len < ATTACKERS {
            if let Some(free) = self.list.get_mut(len) {
                *free = new;
                self.len += 1;
            }
            return;
        }
        let oldest = (0..len)
            .min_by_key(|&index| self.list.get(index).map(|a| a.last))
            .unwrap_or(0);
        // The rest move up, so the list stays in the order first seen.
        if let Some(tail) = self.list.get_mut(oldest..) {
            tail.rotate_left(1);
        }
        if let Some(last) = self.list.last_mut() {
            *last = new;
        }
    }

    /// Keeps only the attackers `keep` accepts, in their order.
    pub fn retain(&mut self, mut keep: impl FnMut(&Attacker) -> bool) {
        let mut kept = 0;
        for index in 0..usize::from(self.len) {
            let Some(&attacker) = self.list.get(index) else {
                break;
            };
            if keep(&attacker) {
                if let Some(at) = self.list.get_mut(kept) {
                    *at = attacker;
                }
                kept += 1;
            }
        }
        for free in self.list.iter_mut().skip(kept) {
            *free = EMPTY;
        }
        self.len = u8::try_from(kept).unwrap_or(0);
    }
}
