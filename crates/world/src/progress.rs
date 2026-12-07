//! [`Progress`]: what a character keeps of its skills between sessions — its learned skills, its quick bar and the
//! buffs that survive a logout — and [`ProgressRecord`], the same as a save writes it and an entry reads it
//! (`docs/spec/combat/skills.md` §1, `docs/spec/characters/data.md`, D89, D97).
//!
//! It also holds what a character earns ([`Earned`]: its experience towards each level, task 5.8,
//! `docs/spec/rewards/experience.md`) and the gold it carries, which changes only through [`Progress::change_gold`]:
//! each change is checked against the limit and logged as a [`GoldEvent`] that waits here until a save that carries
//! it is stored, as item events do (D140, `docs/spec/economy/audit.md`).
//!
//! The combat system changes the skills and the quick bar, the buffs system the saved buffs, the rewards system the
//! experience, through [`crate::Player::progress_mut`], which marks the progress for the engine's next save; the gold,
//! through [`crate::Player::change_gold`] (systems: `game_api::Ctx::change_gold`). A saved buff is kept with the time
//! it ends; a save writes the time left, an entry starts it again from there.

use crate::companions::{AutoRevive, Companion, MateLimits};
use crate::items::WallTime;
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

/// What a character earned: its experience towards its next level, job level and hero level (the `characters`
/// columns `level_xp`, `job_level_xp`, `hero_xp`). Its gold is apart ([`Progress::gold`]): it changes through one path.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Earned {
    /// Experience towards the next level.
    pub level_xp: u64,
    /// Experience towards the next job level.
    pub job_xp: u64,
    /// Experience towards the next hero level.
    pub hero_xp: u64,
}

/// A character's reputation and dignity (the `characters` column `reputation` and `extra.dignity`): what the shops
/// read (reputation prices, the dignity tax, D136) and `player.reputation` and `player.dignity` set. The dignity is kept
/// whole (the game shows it whole; a stored fraction is cut toward zero when the character enters).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Standing {
    /// The reputation; may be negative.
    pub reputation: i64,
    /// The dignity: 0 at best, lower after misdeeds.
    pub dignity: i32,
}

impl Standing {
    /// The dignity icon (1 to 6): 2 at −100 and below, 3 at −200, 4 at −400, 5 at −600, 6 at −800.
    ///
    /// Source: reference server, the player's dignity icon.
    #[must_use]
    pub const fn dignity_icon(&self) -> u8 {
        match self.dignity {
            ..=-800 => 6,
            -799..=-600 => 5,
            -599..=-400 => 4,
            -399..=-200 => 3,
            -199..=-100 => 2,
            _ => 1,
        }
    }
}

/// The options a character starts with, as [`Social::options`] keeps them: get up quickly and the reference server's
/// "UI blocked" (the auto-revives, also on, are [`AutoRevive`]'s). A character whose options are these pays nothing
/// for them in the world (D157: [`Progress`] boxes its ledger only when something in it differs).
///
/// Source: reference server, a new character's options (`persistence`'s starting values).
pub const START_OPTIONS: u32 = (1 << (OPTION_QUICK_GET_UP - 1)) | (1 << (OPTION_UI_BLOCKED - 1));

/// `gop 11`: get up quickly (the bit of [`START_OPTIONS`]).
const OPTION_QUICK_GET_UP: u32 = 11;
/// `gop 17`: the reference server's "UI blocked" (the bit of [`START_OPTIONS`]).
const OPTION_UI_BLOCKED: u32 = 17;

/// A bazaar medal in force: its tier (1 silver, 2 gold) and its end (D167, `characters.extra` version 5).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Medal {
    /// Its tier.
    pub tier: u8,
    /// When it ends.
    pub until: WallTime,
}

/// A character's social state the world carries for its save (`characters.extra` version 5, D157): its options (`gop
/// 1..19`, bit `id - 1` set when set as stored, the two auto-revive bits left to [`AutoRevive`]), until when it is
/// muted, the bazaar medal in force and when it last left a family. Wall-clock times are carried from the database
/// and back, never compared with a clock here (`AGENTS.md` §1.6): the systems that enforce them compare them with
/// the time the host gives (Phase 8's chat, bazaar and families).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Social {
    /// The options' bits.
    pub options: u32,
    /// Until when it may not chat.
    pub muted_until: Option<WallTime>,
    /// Its bazaar medal.
    pub medal: Option<Medal>,
    /// When it last left a family (the rejoin cooldown).
    pub family_left_at: Option<WallTime>,
}

impl Default for Social {
    /// A new character's: the [`START_OPTIONS`], never muted, no medal, never in a family.
    fn default() -> Self {
        Self {
            options: START_OPTIONS,
            muted_until: None,
            medal: None,
            family_left_at: None,
        }
    }
}

impl Social {
    /// Whether option `id` (1 to 32) is set as stored.
    #[must_use]
    pub const fn option(&self, id: u8) -> bool {
        id >= 1 && id <= 32 && self.options & (1 << (id - 1)) != 0
    }

    /// Whether the character may not chat at wall-clock time `now` (`muted_until` after `now`): the one mute rule every
    /// player-authored chat channel checks (D160: map, whisper, group, family, friend, speaker, hero).
    #[must_use]
    pub fn is_muted(&self, now: WallTime) -> bool {
        self.muted_until.is_some_and(|until| until > now)
    }

    /// The options as `stat`'s last field writes them (the client draws its option window from it; D158): the bits as
    /// stored for options 1 to 5 and 10 to 17 (`2^(id-1)`); `64` when a pet's automatic revival is off and `128` when a
    /// partner's is (`auto`); `256` when the mouse aim lock (option 9) is off; options 18 and 19 at `2^19` and `2^20`.
    /// The "cannot attack" and "cannot move" bits (`2^17`, `2^18`) are `cond`'s, not sent here
    /// (`docs/spec/social/options.md` §3).
    ///
    /// Source: reference servers, the `stat` generator (its sum of option flags; open question O1 of
    /// `docs/spec/social/options.md` on the positions of the two revivals).
    #[must_use]
    pub const fn stat_bits(&self, auto: AutoRevive) -> u32 {
        /// Options 1 to 5 and 10 to 17, as stored.
        const STORED: u32 = 0b1_1111_1110_0001_1111;
        let mut bits = self.options & STORED;
        if !auto.pets {
            bits |= 64;
        }
        if !auto.partners {
            bits |= 128;
        }
        if !self.option(9) {
            bits |= 256;
        }
        if self.option(18) {
            bits |= 1 << 19;
        }
        if self.option(19) {
            bits |= 1 << 20;
        }
        bits
    }

    /// Sets or clears option `id` (1 to 32; any other number changes nothing).
    pub const fn set_option(&mut self, id: u8, on: bool) {
        if id >= 1 && id <= 32 {
            if on {
                self.options |= 1 << (id - 1);
            } else {
                self.options &= !(1 << (id - 1));
            }
        }
    }
}

/// What [`Progress`] keeps boxed and only while there is something in it: the gold events waiting to be stored, the
/// standing when it is not the default, and the social state when it is not a new character's (D157).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
struct Ledger {
    gold_events: Vec<PendingGoldEvent>,
    standing: Standing,
    social: Social,
}

impl Ledger {
    fn is_empty(&self) -> bool {
        self.gold_events.is_empty() && self.standing == Standing::default() && self.social == Social::default()
    }
}

/// The reference server's gold limit (1,000,000,000): the content's `world.toml` `[economy] max_gold` holds it, which
/// the engine reads (`game_api::Ctx::gold_limit`); tests without content use this.
///
/// Source: reference server, its maximum gold configuration.
pub const MAX_GOLD: u64 = 1_000_000_000;

/// One change of a character's gold (D140): the append-only gold log (`gold_events`) as the world keeps it until a
/// save that carries it is stored.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GoldEvent {
    /// When, in the shard's time (the host turns it into wall-clock time when it saves it).
    pub at: GameTime,
    /// The change: never 0.
    pub delta: i64,
    /// The gold after it.
    pub balance: u64,
    /// What did it: `pickup`, `command player.gold by <character>`, `npc shop 3 buy`, ...
    pub source: Box<str>,
    /// What else there is to say, as a JSON object's text, if anything.
    pub detail: Option<Box<str>>,
}

impl GoldEvent {
    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.source.len() + self.detail.as_deref().map_or(0, str::len)
    }
}

/// A gold event waiting to be stored, with its key once a snapshot carried it: the version of that snapshot and its
/// order among the gold events that snapshot carried first (the item events' rule, `docs/spec/world/saves.md` §4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingGoldEvent {
    /// The event.
    pub event: GoldEvent,
    /// Its key, once a snapshot carried it: (save version, order).
    pub key: Option<(u64, u32)>,
}

/// Why [`Progress::change_gold`] changed nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GoldRefused {
    /// The gold would pass the limit.
    AboveLimit,
    /// The gold would fall below 0 (not enough gold).
    BelowZero,
}

impl core::fmt::Display for GoldRefused {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::AboveLimit => "the gold would pass the limit",
            Self::BelowZero => "not enough gold",
        })
    }
}

impl std::error::Error for GoldRefused {}

/// A character's progress as a save writes it and an entry reads it (`characters.extra` version 5, and the experience
/// and gold columns), with the gold events not known to be stored.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ProgressRecord {
    /// Its experience.
    pub earned: Earned,
    /// Its gold.
    pub gold: u64,
    /// The gold events not known to be stored, in the order logged, each with its key once a snapshot carried it (an
    /// entry gets those of an older session a takeover hands over).
    pub gold_events: Vec<PendingGoldEvent>,
    /// Its reputation and dignity.
    pub standing: Standing,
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
    /// Its options, mute, bazaar medal and family leave (version 5).
    pub social: Social,
}

/// A character's skills, quick bar and saved buffs in the world (see the module documentation). Every list is kept
/// sorted, so a walk over it is in a fixed order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Progress {
    /// Its experience.
    pub earned: Earned,
    /// Its gold: changed only by [`Progress::change_gold`].
    gold: u64,
    /// The gold events not known to be stored yet and the reputation and dignity; `None` while no event waits and the
    /// standing is the default (boxed: 8 bytes in the box the player row points to, `player_entity_bytes`).
    ledger: Option<Box<Ledger>>,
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
            gold: record.gold,
            ledger: None,
            points: record.points,
            mate_limits: record.mate_limits,
            auto_revive: record.auto_revive,
            ..Self::default()
        };
        progress.ledger = Some(Box::new(Ledger {
            gold_events: record.gold_events.clone(),
            standing: record.standing,
            social: record.social,
        }))
        .filter(|ledger| !ledger.is_empty());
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

    /// The record a save writes at `now`: each buff with the time it has left (none for one that ended), the gold
    /// events waiting with their keys. The companions are the player's ([`crate::World::take_progress_snapshot`] adds
    /// them).
    #[must_use]
    pub fn record(&self, now: GameTime) -> ProgressRecord {
        ProgressRecord {
            earned: self.earned,
            gold: self.gold,
            gold_events: self.gold_events().to_vec(),
            standing: self.standing(),
            points: self.points,
            mate_limits: self.mate_limits,
            auto_revive: self.auto_revive,
            companions: Vec::new(),
            social: self.social(),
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

    /// The gold it carries.
    #[must_use]
    pub const fn gold(&self) -> u64 {
        self.gold
    }

    /// Changes the gold by `delta`, the one way gold changes (D140): refused, changing nothing, when the gold would
    /// pass `limit` or fall below 0, so the caller decides what a refusal means. A change is logged as a gold event
    /// (`source`, `detail`: a JSON object's text) at `at`. A `delta` of 0 changes and logs nothing. Returns the gold
    /// after it.
    ///
    /// The caller marks the progress changed for the next save ([`crate::Player::change_gold`] does).
    ///
    /// # Errors
    /// [`GoldRefused`].
    pub fn change_gold(
        &mut self,
        delta: i64,
        limit: u64,
        at: GameTime,
        source: &str,
        detail: Option<&str>,
    ) -> Result<u64, GoldRefused> {
        let balance = if delta >= 0 {
            self.gold
                .checked_add(delta.unsigned_abs())
                .filter(|&gold| gold <= limit)
                .ok_or(GoldRefused::AboveLimit)?
        } else {
            self.gold
                .checked_sub(delta.unsigned_abs())
                .ok_or(GoldRefused::BelowZero)?
        };
        if delta == 0 {
            return Ok(balance);
        }
        self.gold = balance;
        self.ledger
            .get_or_insert_with(Box::default)
            .gold_events
            .push(PendingGoldEvent {
                event: GoldEvent {
                    at,
                    delta,
                    balance,
                    source: source.into(),
                    detail: detail.map(Into::into),
                },
                key: None,
            });
        Ok(balance)
    }

    /// The gold events not known to be stored yet, in the order logged.
    #[must_use]
    pub fn gold_events(&self) -> &[PendingGoldEvent] {
        self.ledger
            .as_deref()
            .map_or(&[], |ledger| ledger.gold_events.as_slice())
    }

    /// Its reputation and dignity.
    #[must_use]
    pub fn standing(&self) -> Standing {
        self.ledger
            .as_deref()
            .map_or_else(Standing::default, |ledger| ledger.standing)
    }

    /// Sets its reputation and dignity (the caller marks the progress changed: `Player::progress_mut`).
    pub fn set_standing(&mut self, standing: Standing) {
        self.ledger.get_or_insert_with(Box::default).standing = standing;
        if self.ledger.as_deref().is_some_and(Ledger::is_empty) {
            self.ledger = None;
        }
    }

    /// Its options, mute, bazaar medal and family leave (D157).
    #[must_use]
    pub fn social(&self) -> Social {
        self.ledger
            .as_deref()
            .map_or_else(Social::default, |ledger| ledger.social)
    }

    /// Sets its social state (the caller marks the progress changed: `Player::progress_mut`); a new character's state
    /// lets go of the box when nothing else is in it.
    pub fn set_social(&mut self, social: Social) {
        self.ledger.get_or_insert_with(Box::default).social = social;
        if self.ledger.as_deref().is_some_and(Ledger::is_empty) {
            self.ledger = None;
        }
    }

    /// For the engine's save: gives each gold event not yet carried by a snapshot its key in the snapshot of
    /// `version` (its number, then the order among those), as [`crate::items::Inventory`] does its item events.
    pub(crate) fn key_gold_events(&mut self, version: u64) {
        let mut seq = 0u32;
        for pending in self.ledger.iter_mut().flat_map(|ledger| ledger.gold_events.iter_mut()) {
            if pending.key.is_none() {
                pending.key = Some((version, seq));
                seq += 1;
            }
        }
    }

    /// For the engine's save: the newest snapshot sent is stored, so is every gold event a snapshot carried.
    pub(crate) fn gold_events_stored(&mut self) {
        if let Some(ledger) = &mut self.ledger {
            ledger.gold_events.retain(|pending| pending.key.is_none());
            if ledger.is_empty() {
                self.ledger = None;
            }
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
            + self.ledger.as_ref().map_or(0, |ledger| {
                size_of::<Ledger>() + ledger.gold_events.capacity() * size_of::<PendingGoldEvent>()
            })
            + self
                .gold_events()
                .iter()
                .map(|pending| pending.event.heap_bytes())
                .sum::<usize>()
    }
}
