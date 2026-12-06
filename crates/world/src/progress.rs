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
/// then the inventory slot, the skill's cast ID or an emote's number).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct QuickEntry {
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

/// A character's progress as a save writes it and an entry reads it (`characters.extra` version 3, and the experience
/// and gold columns).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProgressRecord {
    /// Its experience and gold.
    pub earned: Earned,
    /// The learned skills, by number.
    pub skills: Vec<SkillVnum>,
    /// The quick bar slots that hold something, by bar then slot.
    pub quick: Vec<QuickEntry>,
    /// The saved buffs, with the time each has left.
    pub buffs: Vec<BuffRecord>,
}

/// A character's skills, quick bar and saved buffs in the world (see the module documentation). Every list is kept
/// sorted, so a walk over it is in a fixed order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// Its experience and gold.
    pub earned: Earned,
    skills: Vec<SkillVnum>,
    quick: Vec<QuickEntry>,
    /// The buffs that survive a logout, kept by the buffs system: the card and caster level of each, and when it ends.
    pub buffs: Vec<SavedBuff>,
}

impl Progress {
    /// The progress of a record, its buffs ending their time left after `now`. Skills and slots out of order or twice
    /// are sorted and kept once; quick bar slots outside the bars are dropped.
    #[must_use]
    pub fn restore(record: &ProgressRecord, now: GameTime) -> Self {
        let mut progress = Self {
            earned: record.earned,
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

    /// The record a save writes at `now`: each buff with the time it has left (none for one that ended).
    #[must_use]
    pub fn record(&self, now: GameTime) -> ProgressRecord {
        ProgressRecord {
            earned: self.earned,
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

    /// The quick bar slots that hold something, by bar then slot.
    #[must_use]
    pub fn quick(&self) -> &[QuickEntry] {
        &self.quick
    }

    /// What a quick bar slot holds.
    #[must_use]
    pub fn quick_slot(&self, bar: u8, slot: u8) -> Option<QuickEntry> {
        self.quick_index(bar, slot)
            .ok()
            .and_then(|at| self.quick.get(at).copied())
    }

    /// Puts `entry` in its slot (replacing what was there); whether the slot exists.
    pub fn set_quick(&mut self, entry: QuickEntry) -> bool {
        if entry.bar >= QUICK_BARS || entry.slot >= QUICK_SLOTS {
            return false;
        }
        match self.quick_index(entry.bar, entry.slot) {
            Ok(at) => {
                if let Some(old) = self.quick.get_mut(at) {
                    *old = entry;
                }
            }
            Err(at) => self.quick.insert(at, entry),
        }
        true
    }

    /// Empties a quick bar slot; what it held.
    pub fn clear_quick(&mut self, bar: u8, slot: u8) -> Option<QuickEntry> {
        let at = self.quick_index(bar, slot).ok()?;
        Some(self.quick.remove(at))
    }

    fn quick_index(&self, bar: u8, slot: u8) -> Result<usize, usize> {
        self.quick
            .binary_search_by_key(&(bar, slot), |entry| (entry.bar, entry.slot))
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.skills.capacity() * size_of::<SkillVnum>()
            + self.quick.capacity() * size_of::<QuickEntry>()
            + self.buffs.capacity() * size_of::<SavedBuff>()
    }
}
