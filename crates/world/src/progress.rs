//! [`Progress`]: what a character keeps of its skills between sessions — its learned skills, its quick bar and the
//! buffs that survive a logout — and [`ProgressRecord`], the same as a save writes it and an entry reads it
//! (`docs/spec/combat/skills.md` §1, `docs/spec/characters/data.md`, D89, D97).
//!
//! It also holds what a character earns ([`Earned`]: its experience towards each level and its gold, task 5.8,
//! `docs/spec/rewards/experience.md`).
//!
//! The combat system changes the skills and the quick bar, the buffs system the saved buffs, the rewards and inventory
//! systems the experience and gold, through [`crate::Player::progress_mut`], which marks the progress for the engine's
//! next save. A saved buff is kept with the
//! time it ends; a save writes the time left, an entry starts it again from there.

use crate::companions::{AutoRevive, Companion, MateLimits};
use crate::time::GameTime;
use ids::{CardId, SkillVnum};

/// How many quick bars a character has (`qslot 0`, `qslot 1`).
///
/// Source: reference server, quick list (two tabs sent at entry).
pub const QUICK_BARS: u8 = 2;

/// How many slots a quick bar has.
///
/// Source: reference server, quick list (30 elements per tab).
pub const QUICK_SLOTS: u8 = 30;

/// What a quick bar slot holds: the client's three numbers, as `qset` gives them and `qslot` sends them back.
///
/// Source: reference server, quick list entry (type: 0 an item, 1 a skill; then the inventory pocket or the skill tab,
/// then the inventory slot, the skill's cast ID or an emote's number; its morph: one set of bars per specialist card,
/// 0 untransformed).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct QuickEntry {
    /// The morph whose bars it belongs to: a specialist card's item `morph`, 0 untransformed (D111).
    pub morph: u16,
    /// The bar (0 or 1).
    pub bar: u8,
    /// The slot (0 to 29).
    pub slot: u8,
    /// `0`: an item; `1`: a skill.
    pub kind: u8,
    /// The pocket of an item, or the tab of a skill (0 passive, 1 skill, 2 upgrade, 3 emote).
    pub group: i16,
    /// The slot of an item, the cast ID of a skill, an emote's number.
    pub value: i16,
}

/// A buff that survives a logout, while the character is in the world: its card, its caster's level, when it ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SavedBuff {
    /// The card.
    pub card: CardId,
    /// The level it was applied at.
    pub level: u8,
    /// When it ends.
    pub ends: GameTime,
}

/// A saved buff as stored: the time it has left.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BuffRecord {
    /// The card.
    pub card: CardId,
    /// The level it was applied at.
    pub level: u8,
    /// Milliseconds left.
    pub remaining_ms: u64,
}

/// The most specialist points of the daily pool.
///
/// Source: reference server, its minimum and maximum configuration (basic specialist points 10,000).
pub const MAX_NORMAL_POINTS: u32 = 10_000;

/// The most additional specialist points.
///
/// Source: reference server, its minimum and maximum configuration (additional specialist points 1,000,000).
pub const MAX_ADDITIONAL_POINTS: u32 = 1_000_000;

/// A character's specialist point pool (D109): the daily points, the additional ones, and the day the daily ones were
/// last refilled (`docs/spec/specialists/points.md`). The default is a new character's: the daily points full, never
/// refilled (reference server: a new character's specialist points, 10,000).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct PointPool {
    /// The daily points, 0 to [`MAX_NORMAL_POINTS`].
    pub normal: u32,
    /// The additional points, 0 to [`MAX_ADDITIONAL_POINTS`].
    pub additional: u32,
    /// The day the daily points were last refilled (the runtime's day number, `DayChanged`); 0 for never.
    pub refilled_day: u32,
}

impl Default for PointPool {
    fn default() -> Self {
        Self {
            normal: MAX_NORMAL_POINTS,
            additional: 0,
            refilled_day: 0,
        }
    }
}

impl PointPool {
    /// Whether both pools are empty.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.normal == 0 && self.additional == 0
    }

    /// Takes `cost` points, from the daily pool first, then from the additional one (owner question 4); whether any
    /// was left to take.
    pub fn drain(&mut self, cost: u32) -> bool {
        if self.is_empty() {
            return false;
        }
        let from_normal = cost.min(self.normal);
        self.normal -= from_normal;
        self.additional = self.additional.saturating_sub(cost - from_normal);
        true
    }

    /// Refills the daily pool to `max` on `day` when it was last refilled before it; whether it was due. A pool never
    /// refilled (a new character's, [`MAX_NORMAL_POINTS`] until then) is set to `max`, so a new character never holds
    /// more than the content allows; a pool refilled before keeps a balance above `max` (set by a game master, or
    /// before the content lowered it).
    pub fn refill(&mut self, day: u32, max: u32) -> bool {
        if day <= self.refilled_day {
            return false;
        }
        self.normal = if self.refilled_day == 0 {
            max
        } else {
            self.normal.max(max)
        };
        self.refilled_day = day;
        true
    }
}

/// What a character earned: its experience towards its next level, job level and hero level, and the gold it carries
/// (the `characters` columns `level_xp`, `job_level_xp`, `hero_xp`, `gold`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Earned {
    /// Experience towards the next level.
    pub level_xp: u64,
    /// Experience towards the next job level.
    pub job_xp: u64,
    /// Experience towards the next hero level.
    pub hero_xp: u64,
    /// Gold carried.
    pub gold: u64,
}

/// A character's progress as a save writes it and an entry reads it (`characters.extra` version 4, and the experience
/// and gold columns).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProgressRecord {
    /// Its experience and gold.
    pub earned: Earned,
    /// Its specialist point pool.
    pub points: PointPool,
    /// The learned skills, by number.
    pub skills: Vec<SkillVnum>,
    /// The quick bar slots that hold something, by bar then slot.
    pub quick: Vec<QuickEntry>,
    /// The saved buffs, with the time each has left.
    pub buffs: Vec<BuffRecord>,
    /// How many pets and partners it may own.
    pub mate_limits: MateLimits,
    /// Whether its fallen companions come back by a saver.
    pub auto_revive: AutoRevive,
    /// Its pets and partners (`mates` rows, migration 0005), by kind then slot, none on a map.
    pub companions: Vec<Companion>,
}

/// A character's skills, quick bar and saved buffs in the world (see the module documentation). Every list is kept
/// sorted, so a walk over it is in a fixed order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// Its experience and gold.
    pub earned: Earned,
    /// Its specialist point pool (the specialists system's).
    pub points: PointPool,
    skills: Vec<SkillVnum>,
    quick: Vec<QuickEntry>,
    /// The buffs that survive a logout, kept by the buffs system: the card and caster level of each, and when it ends.
    pub buffs: Vec<SavedBuff>,
    /// How many pets and partners it may own (never changed in play yet: slot expansions are a later phase).
    pub mate_limits: MateLimits,
    /// Whether its fallen companions come back by a saver (never changed in play yet: the option packet is later).
    pub auto_revive: AutoRevive,
}

impl Progress {
    /// The progress of a record, its buffs ending their time left after `now`. Skills and slots out of order or twice
    /// are sorted and kept once; quick bar slots outside the bars are dropped.
    #[must_use]
    pub fn restore(record: &ProgressRecord, now: GameTime) -> Self {
        let mut progress = Self {
            earned: record.earned,
            points: record.points,
            mate_limits: record.mate_limits,
            auto_revive: record.auto_revive,
            ..Self::default()
        };
        for &skill in &record.skills {
            progress.learn(skill);
        }
        for &entry in &record.quick {
            progress.set_quick(entry);
        }
        progress.buffs = record
            .buffs
            .iter()
            .map(|buff| SavedBuff {
                card: buff.card,
                level: buff.level,
                ends: now.plus_millis(buff.remaining_ms),
            })
            .collect();
        progress
    }

    /// The record a save writes at `now`: each buff with the time it has left (none for one that ended). The
    /// companions are the player's ([`crate::World::take_progress_snapshot`] adds them).
    #[must_use]
    pub fn record(&self, now: GameTime) -> ProgressRecord {
        ProgressRecord {
            earned: self.earned,
            points: self.points,
            mate_limits: self.mate_limits,
            auto_revive: self.auto_revive,
            companions: Vec::new(),
            skills: self.skills.clone(),
            quick: self.quick.clone(),
            buffs: self
                .buffs
                .iter()
                .filter(|buff| buff.ends > now)
                .map(|buff| BuffRecord {
                    card: buff.card,
                    level: buff.level,
                    remaining_ms: buff.ends.millis_since(now),
                })
                .collect(),
        }
    }

    /// The learned skills, by number.
    #[must_use]
    pub fn skills(&self) -> &[SkillVnum] {
        &self.skills
    }

    /// Whether `skill` is learned.
    #[must_use]
    pub fn knows(&self, skill: SkillVnum) -> bool {
        self.skills.binary_search(&skill).is_ok()
    }

    /// Learns `skill`; whether it was new.
    pub fn learn(&mut self, skill: SkillVnum) -> bool {
        match self.skills.binary_search(&skill) {
            Ok(_) => false,
            Err(at) => {
                self.skills.insert(at, skill);
                true
            }
        }
    }

    /// Forgets `skill`; whether it was learned.
    pub fn forget(&mut self, skill: SkillVnum) -> bool {
        match self.skills.binary_search(&skill) {
            Ok(at) => {
                self.skills.remove(at);
                true
            }
            Err(_) => false,
        }
    }

    /// The quick bar slots that hold something, by morph, bar then slot.
    #[must_use]
    pub fn quick(&self) -> &[QuickEntry] {
        &self.quick
    }

    /// The quick bar slots of `morph`'s bars that hold something, by bar then slot.
    #[must_use]
    pub fn quick_of(&self, morph: u16) -> &[QuickEntry] {
        let start = self.quick.partition_point(|entry| entry.morph < morph);
        let end = self.quick.partition_point(|entry| entry.morph <= morph);
        &self.quick[start..end]
    }

    /// What a quick bar slot of `morph`'s bars holds.
    #[must_use]
    pub fn quick_slot(&self, morph: u16, bar: u8, slot: u8) -> Option<QuickEntry> {
        self.quick_index(morph, bar, slot)
            .ok()
            .and_then(|at| self.quick.get(at).copied())
    }

    /// Puts `entry` in its slot (replacing what was there); whether the slot exists.
    pub fn set_quick(&mut self, entry: QuickEntry) -> bool {
        if entry.bar >= QUICK_BARS || entry.slot >= QUICK_SLOTS {
            return false;
        }
        match self.quick_index(entry.morph, entry.bar, entry.slot) {
            Ok(at) => {
                if let Some(old) = self.quick.get_mut(at) {
                    *old = entry;
                }
            }
            Err(at) => self.quick.insert(at, entry),
        }
        true
    }

    /// Empties a quick bar slot of `morph`'s bars; what it held.
    pub fn clear_quick(&mut self, morph: u16, bar: u8, slot: u8) -> Option<QuickEntry> {
        let at = self.quick_index(morph, bar, slot).ok()?;
        Some(self.quick.remove(at))
    }

    fn quick_index(&self, morph: u16, bar: u8, slot: u8) -> Result<usize, usize> {
        self.quick
            .binary_search_by_key(&(morph, bar, slot), |entry| (entry.morph, entry.bar, entry.slot))
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.skills.capacity() * size_of::<SkillVnum>()
            + self.quick.capacity() * size_of::<QuickEntry>()
            + self.buffs.capacity() * size_of::<SavedBuff>()
    }
}
