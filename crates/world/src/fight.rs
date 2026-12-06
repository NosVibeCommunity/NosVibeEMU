//! [`Fight`]: a player's state in combat — alive or dead, the skill it is casting, its cooldowns, when it last took
//! damage and used a skill (regeneration waits for both), its next regeneration, and a game master's hit trace
//! (`docs/spec/combat/skills.md`, `hits.md`, `death.md`). The combat system's: derived from play, never saved.
//!
//! Every deadline here (a cast landing, a cooldown's `sr`, a regeneration, a dead player's dialog and forced revival)
//! is a time the combat system's map tick checks, not a timer: the state is plain data, which a recording writes down
//! (`docs/spec/toolkit/recorder.md`), and nothing has to be cancelled when it no longer applies.

use crate::entity::Entity;
use crate::player::PlayerKey;
use crate::time::GameTime;
use content::CellPos;
use ids::SkillVnum;
use std::collections::VecDeque;

/// What a skill being cast is aimed at.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Aim {
    /// An entity (`u_s`), with the cell a dash lands on.
    Entity {
        /// The target.
        target: Entity,
        /// A dash's cell.
        dash: Option<CellPos>,
    },
    /// A cell (`u_as`).
    Cell(CellPos),
}

/// A skill being cast: it lands when its cast time is over (`ct` was sent when it started).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cast {
    /// The skill.
    pub skill: SkillVnum,
    /// What it is aimed at.
    pub aim: Aim,
    /// When it lands.
    pub ends: GameTime,
}

/// A skill cooling down: usable again at `ready`, when `sr` is sent and the entry goes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Cooldown {
    /// The skill.
    pub skill: SkillVnum,
    /// Its cast ID (what `sr` names).
    pub cast_id: u16,
    /// When it is usable again.
    pub ready: GameTime,
}

/// The most hits a traced player's log keeps (`$trace <hit>`; plan D93).
pub const TRACE_HITS: usize = 16;

/// A game master's trace of a player's hits (`combat.trace`): who reads its lines, the number of the next hit and the
/// last [`TRACE_HITS`] hits' full breakdowns. Allocated only while tracing.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct HitLog {
    /// The game master who gets a chat line per hit; `None` when an operator turned it on (the hits are kept only).
    pub watcher: Option<PlayerKey>,
    /// The number the next hit gets.
    pub next: u32,
    /// The last hits: number and breakdown, oldest first.
    pub hits: VecDeque<(u32, String)>,
}

impl HitLog {
    /// Keeps a hit's breakdown; its number. The oldest goes past [`TRACE_HITS`].
    pub fn push(&mut self, breakdown: String) -> u32 {
        let number = self.next;
        self.next = self.next.wrapping_add(1);
        if self.hits.len() == TRACE_HITS {
            self.hits.pop_front();
        }
        self.hits.push_back((number, breakdown));
        number
    }

    /// A kept hit's breakdown.
    #[must_use]
    pub fn get(&self, number: u32) -> Option<&str> {
        self.hits
            .iter()
            .find(|(n, _)| *n == number)
            .map(|(_, text)| text.as_str())
    }
}

/// A player's state in combat (see the module documentation).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Fight {
    /// When it died; `None` while it lives.
    pub dead_since: Option<GameTime>,
    /// Whether a dead player was offered the revival dialog.
    pub revive_asked: bool,
    /// When it last lost HP to damage.
    pub last_damage: Option<GameTime>,
    /// When it last used a skill.
    pub last_skill: Option<GameTime>,
    /// The skill it is casting.
    pub cast: Option<Cast>,
    /// Its skills cooling down, in the order used.
    pub cooldowns: Vec<Cooldown>,
    /// Its next regeneration, while its HP or MP is below its maximum.
    pub regen_at: Option<GameTime>,
    /// A game master's trace of its hits, while tracing (`combat.trace`).
    pub trace: Option<Box<HitLog>>,
    /// When its specialist bar started (`sl 0`), while it runs: `sl 1` transforms once it is over (the specialists
    /// system's, `docs/spec/specialists/transformation.md`).
    pub specialist_bar: Option<GameTime>,
    /// When its specialist card may be used again after turning back, while that wait runs (`sd 0` when it ends).
    pub specialist_ready: Option<GameTime>,
    /// When it last used a recovery potion: the next waits (the inventory system's, `docs/spec/items/use.md`).
    pub last_potion: Option<GameTime>,
}

impl Fight {
    /// Whether it is dead.
    #[must_use]
    pub const fn is_dead(&self) -> bool {
        self.dead_since.is_some()
    }

    /// When `skill` is usable again, if it is cooling down at `now`.
    #[must_use]
    pub fn cooling(&self, skill: SkillVnum, now: GameTime) -> Option<GameTime> {
        self.cooldowns
            .iter()
            .find(|cooldown| cooldown.skill == skill && cooldown.ready > now)
            .map(|cooldown| cooldown.ready)
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.cooldowns.capacity() * size_of::<Cooldown>()
            + self.trace.as_ref().map_or(0, |log| {
                size_of::<HitLog>()
                    + log.hits.capacity() * size_of::<(u32, String)>()
                    + log.hits.iter().map(|(_, text)| text.capacity()).sum::<usize>()
            })
    }
}
