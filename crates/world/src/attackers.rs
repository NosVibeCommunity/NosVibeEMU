//! [`Attackers`]: whom a monster remembers as its targets (`docs/spec/monsters/ai.md` §3), and the damage each dealt
//! it while listed (`docs/spec/combat/hits.md` §5: experience and drop ownership read it): a bounded list kept in its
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

/// One remembered attacker: who, when it last hit (or was noticed, or was in reach), and the damage it dealt while
/// listed.
///
/// Source: reference server, a monster's targets and its damage per player (added on each hit, forgotten with the
/// target when its attention ends or the monster forgets all).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Attacker {
    /// Who.
    pub entity: Entity,
    /// When it was last seen to fight the monster: its attention runs from then.
    pub last: GameTime,
    /// The damage it dealt the monster while listed (0: noticed, never hit).
    pub damage: u64,
}

/// A free place of the list.
const EMPTY: Attacker = Attacker {
    entity: Entity::Player(PlayerKey(SlabKey::new(u32::MAX, u32::MAX))),
    last: GameTime::ZERO,
    damage: 0,
};

/// A monster's attackers, at most [`ATTACKERS`], each entity once: those that dealt damage first, in the order of their
/// first damage, then the others in the order first seen.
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
    /// The attackers: those that dealt damage, in the order of their first damage, then the others in the order first
    /// seen.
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
        self.note_damage(entity, at, 0);
    }

    /// [`Attackers::note`], adding `damage` to what `entity` dealt (a newcomer starts from it). An attacker's first
    /// damage moves it after the others that dealt damage, before those that dealt none.
    pub fn note_damage(&mut self, entity: Entity, at: GameTime, damage: u64) {
        let len = usize::from(self.len);
        if let Some(index) = self.list.iter().take(len).position(|known| known.entity == entity) {
            let mut first = false;
            if let Some(known) = self.list.get_mut(index) {
                first = known.damage == 0 && damage > 0;
                known.last = known.last.max(at);
                known.damage = known.damage.saturating_add(damage);
            }
            if first {
                self.lead(index);
            }
            return;
        }
        let new = Attacker {
            entity,
            last: at,
            damage,
        };
        if len < ATTACKERS {
            if let Some(free) = self.list.get_mut(len) {
                *free = new;
                self.len += 1;
            }
        } else {
            let oldest = (0..len)
                .min_by_key(|&index| self.list.get(index).map(|a| a.last))
                .unwrap_or(0);
            // The rest move up, so the list keeps its order.
            if let Some(tail) = self.list.get_mut(oldest..) {
                tail.rotate_left(1);
            }
            if let Some(last) = self.list.last_mut() {
                *last = new;
            }
        }
        if damage > 0 {
            self.lead(usize::from(self.len) - 1);
        }
    }

    /// Moves the attacker at `index`, which just dealt its first damage, after the others that dealt damage (they lead
    /// the list, in the order of their first damage), before those that dealt none.
    ///
    /// Source: reference server, the drop owner is the first of its damagers (council P5B: not the first noticed).
    fn lead(&mut self, index: usize) {
        let to = self
            .list
            .iter()
            .take(index)
            .position(|attacker| attacker.damage == 0)
            .unwrap_or(index);
        if let Some(moved) = self.list.get_mut(to..=index) {
            moved.rotate_right(1);
        }
    }

    /// The first attacker to deal damage: the monster's first damager (experience and drop owner, `hits.md` §5).
    #[must_use]
    pub fn first_damager(&self) -> Option<Entity> {
        self.as_slice()
            .iter()
            .find(|attacker| attacker.damage > 0)
            .map(|attacker| attacker.entity)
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
