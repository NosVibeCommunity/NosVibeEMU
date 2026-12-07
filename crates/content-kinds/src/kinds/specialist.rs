//! The `specialists` kind: the rules and tables of player specialist cards (`specialists.toml`; decisions D109–D114
//! and D125 of `docs/plan/phase-6.md`): the transformation's timings, the character's point pools and their drain,
//! the free points by card level and upgrade, the four point kinds' cost tables, what each level of a kind gives,
//! the card experience tables and the wings' buffs. Not in the client: converted once from the reference server's
//! code and data (D69's rule: then ours). The rules that read them live in the systems (specialists, stats, rewards);
//! each value's meaning is in `docs/spec/content/format.md` §2.

use crate::kinds::card_upgrade::{
    Blessing, CardGroup, CardStones, CardUpgradeStep, CardUpgrades, FreeScroll, PerfectionEffects, PerfectionStep,
    PerfectionWeights, Sigil, UpgradeBuff, WingsItem, WingsLook,
};
use crate::kinds::item::XpTable;
use crate::kinds::progression::LevelTimes;
use crate::problem::{Location, Problem, Reason};
use crate::reload::ContentKind;
use ids::CardId;
use serde::{Deserialize, Serialize};

/// The highest card level any table may name.
pub const MAX_CARD_LEVEL: u8 = 99;

/// The highest upgrade the free points and the level cap may name (the client's +20).
pub const MAX_UPGRADE: u8 = 20;

/// The longest a transformation timing may be: ten minutes.
pub const MAX_TIMING_MS: u32 = 600_000;

/// `specialists.toml` as written.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SpecialistsDoc {
    /// The transformation's timings.
    pub transform: Transform,
    /// The character's point pools and their drain.
    pub points: Points,
    /// The free points a card has to spend.
    pub free_points: FreePoints,
    /// How many points each level of a kind costs.
    pub costs: ByPointKind<Vec<Tier>>,
    /// What a kind's level gives as a value (damage, defence, element, HP and MP percent).
    pub effects: ByPointKind<Vec<Tier>>,
    /// What a kind gives at fixed levels.
    pub bonuses: ByPointKind<Vec<LevelBonus>>,
    /// The card experience tables.
    pub experience: SpecialistExperience,
    /// The buffs of each wings design.
    #[serde(default)]
    pub wings: Vec<Wings>,
    /// `[[card_group]]`: named sets of cards the souls and stones apply to. Format 5.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub card_group: Vec<CardGroup>,
    /// `[[upgrade]]`: an attempt on a card at an upgrade, +1 to +20. Format 5.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upgrade: Vec<CardUpgradeStep>,
    /// `[[free_scroll]]`: the scrolls that upgrade their own cards for free. Format 5.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub free_scroll: Vec<FreeScroll>,
    /// `[[perfection]]`: an attempt on a card by its perfection count. Format 5.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub perfection: Vec<PerfectionStep>,
    /// `[[stones]]`: the stone a group's cards spend on perfection. Format 5.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub stones: Vec<CardStones>,
    /// `[[upgrade_buff]]`: the buff of a card at +18 to +20 while transformed. Format 5.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub upgrade_buff: Vec<UpgradeBuff>,
    /// `[[wings_item]]`: items that give a card a random wings look. Format 5.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wings_item: Vec<WingsItem>,
    /// `[[wings_look]]`: the look of each wings design. Format 5.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub wings_look: Vec<WingsLook>,
    /// `[sigil]`: the item that upgrades a card below an upgrade for free. Format 5.
    #[serde(default)]
    pub sigil: Sigil,
    /// `revival`: the items that bring a destroyed card back. Format 5.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub revival: Vec<u32>,
    /// `[perfection_weights]`: how often each perfection value is drawn. Format 5.
    #[serde(default)]
    pub perfection_weights: PerfectionWeights,
    /// `[perfection_effects]`: what a perfection point gives while transformed. Format 5.
    #[serde(default)]
    pub perfection_effects: PerfectionEffects,
    /// `[blessing]`: the +20 dragon blessing. Format 5.
    #[serde(default)]
    pub blessing: Blessing,
}

/// `[transform]`: the timings of transforming and turning back (milliseconds).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    /// The bar the client shows before transforming; `sl 1` earlier is refused.
    pub bar_ms: u32,
    /// After turning back, a card may not be used again for this long (owner question 3: 10 s; the official game
    /// waits 30 s).
    pub cooldown_ms: u32,
    /// Transforming is refused this soon after a skill.
    pub after_skill_ms: u32,
    /// Turning back is refused this soon after a skill.
    pub turn_back_after_skill_ms: u32,
}

/// `[points]`: the character's two pools (D109).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Points {
    /// The most normal points; the daily refill sets the normal pool to it.
    pub max_normal: u32,
    /// The most additional points.
    pub max_additional: u32,
    /// While draining, the card's `specialist.points` are taken every this many milliseconds.
    pub drain_interval_ms: u32,
    /// The drain runs while a skill was used within this many milliseconds.
    pub drain_window_ms: u32,
    /// While draining, `sp` is sent every this many milliseconds.
    pub show_interval_ms: u32,
    /// Buff cards whose holder's pools do not drain.
    #[serde(default)]
    pub no_drain_cards: Vec<u16>,
}

/// `[free_points]`: a card's points to spend, `max(0, level − from_level) × per_level + by_upgrade[upgrade]`, and the
/// highest effective level of a kind by upgrade.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FreePoints {
    /// Card levels above this one give points.
    pub from_level: u8,
    /// Points per card level above `from_level`.
    pub per_level: u16,
    /// The points an upgrade adds, by upgrade from +0.
    pub by_upgrade: Vec<u16>,
    /// The highest effective level of a kind, by upgrade bands (`up_to_upgrade` rising; the last reaches every
    /// upgrade above).
    pub level_cap: Vec<UpgradeCap>,
}

/// A band of the level cap: up to `up_to_upgrade`, `level`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct UpgradeCap {
    /// The highest upgrade of the band.
    pub up_to_upgrade: u8,
    /// The cap.
    pub level: u8,
}

/// The four kinds of points a card spends (`sl 10 <attack> <defence> <element> <hp_mp>`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PointKind {
    /// Attack.
    Attack,
    /// Defence.
    Defence,
    /// Element.
    Element,
    /// HP and MP.
    HpMp,
}

impl PointKind {
    /// Every kind, in the client's order.
    pub const ALL: [Self; 4] = [Self::Attack, Self::Defence, Self::Element, Self::HpMp];

    /// Its name in documents.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Attack => "attack",
            Self::Defence => "defence",
            Self::Element => "element",
            Self::HpMp => "hp_mp",
        }
    }
}

/// A value per point kind.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ByPointKind<T> {
    /// Attack.
    pub attack: T,
    /// Defence.
    pub defence: T,
    /// Element.
    pub element: T,
    /// HP and MP.
    pub hp_mp: T,
}

impl<T> ByPointKind<T> {
    /// The value of a kind.
    #[must_use]
    pub const fn get(&self, kind: PointKind) -> &T {
        match kind {
            PointKind::Attack => &self.attack,
            PointKind::Defence => &self.defence,
            PointKind::Element => &self.element,
            PointKind::HpMp => &self.hp_mp,
        }
    }
}

/// One row of a tiered table, for inputs up to `up_to` (rows in rising order; the first row holding the input
/// counts): a cost table turns points into a level, `base + (points − from) / step` (rounded down); an effect table
/// turns a level into a value, `base + (level − from) × step`. `from` is written: the reference tables do not always
/// start a row where the previous one ended.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Tier {
    /// The highest input of the row.
    pub up_to: u16,
    /// The input the row counts from.
    #[serde(default)]
    pub from: u16,
    /// The output at `from`.
    #[serde(default)]
    pub base: u32,
    /// Points per level (cost tables), or the value per level (effect tables).
    pub step: u16,
}

impl Tier {
    /// The level `points` buy in a cost table: past the last row, the last row's level at its `up_to`.
    #[must_use]
    pub fn level(tiers: &[Self], points: u16) -> u32 {
        let (row, input) = Self::row(tiers, points);
        row.map_or(0, |row| {
            row.base + u32::from(input.saturating_sub(row.from)) / u32::from(row.step.max(1))
        })
    }

    /// The value `level` gives in an effect table: past the last row, the last row's value at its `up_to`.
    #[must_use]
    pub fn value(tiers: &[Self], level: u16) -> i64 {
        let (row, input) = Self::row(tiers, level);
        row.map_or(0, |row| {
            i64::from(row.base) + (i64::from(input) - i64::from(row.from)) * i64::from(row.step)
        })
    }

    /// The row holding `input` and the input it reads (`up_to` of the last row past the table).
    fn row(tiers: &[Self], input: u16) -> (Option<&Self>, u16) {
        match tiers.iter().find(|row| input <= row.up_to) {
            Some(row) => (Some(row), input),
            None => (tiers.last(), tiers.last().map_or(0, |row| row.up_to)),
        }
    }
}

/// What a point kind gives from a level on (bonuses add up: every row at or below the effective level counts).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LevelBonus {
    /// From this effective level.
    pub level: u8,
    /// Damage (least and most).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub damage: u16,
    /// Hit rate.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub hit_rate: u16,
    /// Critical chance, in percent.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub crit_chance: u16,
    /// Critical damage, in percent.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub crit_damage: u16,
    /// Dodge (melee and ranged).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub dodge: u16,
    /// Defence (melee, ranged and magic).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub defence: u16,
    /// Magic defence alone.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub magic_defence: u16,
    /// Chance to take no critical hit (the client's critical dodge), in percent.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub crit_dodge: u16,
    /// Every resistance (fire, water, light, shadow).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub resistances: u16,
    /// Element rate.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub element_rate: u16,
    /// Maximum HP.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub hp: u32,
    /// Maximum MP.
    #[serde(default, skip_serializing_if = "is_zero_u32")]
    pub mp: u32,
}

/// `[experience]`: what a card needs per level, by its table (`specialist.xp_table` of the item).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SpecialistExperience {
    /// The highest card level.
    pub max_level: u8,
    /// The experience a card of level `n` needs for `n + 1`, from level 1: most cards.
    pub normal: Vec<u64>,
    /// The same for the fun cards.
    pub fun: Vec<u64>,
    /// The same for the side-job cards.
    pub side_job: Vec<u64>,
    /// A low-level card's multiplier of the experience it gains, by card level (`up_to_level` rising; 1 above).
    #[serde(default)]
    pub low_level: Vec<LevelTimes>,
    /// From this card level on, the character keeps `character_job_percent` of its job experience while
    /// transformed; below it none.
    pub character_job_from_level: u8,
    /// See `character_job_from_level`.
    pub character_job_percent: u8,
}

/// `[[wings]]`: a wings design and the buffs it gives while transformed.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Wings {
    /// The design (the card's `wings`).
    pub design: u8,
    /// Its buff cards, permanent while transformed.
    pub cards: Vec<u16>,
}

/// The specialist rules and tables, checked ([`crate::reload::ContentPart::SpecialistRules`]). Empty (every table
/// empty, every timing 0) when the content has no `specialists.toml`: [`Specialists::is_present`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Specialists {
    present: bool,
    doc: SpecialistsDoc,
    /// The format 5 card tables, checked and sorted.
    cards: CardUpgrades,
}

impl Specialists {
    /// Whether the content has `specialists.toml`.
    #[must_use]
    pub const fn is_present(&self) -> bool {
        self.present
    }

    /// `[transform]`.
    #[must_use]
    pub const fn transform(&self) -> &Transform {
        &self.doc.transform
    }

    /// `[points]`.
    #[must_use]
    pub const fn points(&self) -> &Points {
        &self.doc.points
    }

    /// Whether `card` stops the drain.
    #[must_use]
    pub fn stops_drain(&self, card: CardId) -> bool {
        self.doc.points.no_drain_cards.contains(&card.get())
    }

    /// `[free_points]`.
    #[must_use]
    pub const fn free_points_table(&self) -> &FreePoints {
        &self.doc.free_points
    }

    /// The points a card of `level` at `upgrade` has to spend (before what it spent).
    #[must_use]
    pub fn free_points(&self, level: u8, upgrade: u8) -> u32 {
        let table = &self.doc.free_points;
        let by_level = u32::from(level.saturating_sub(table.from_level)) * u32::from(table.per_level);
        let by_upgrade = table.by_upgrade.get(usize::from(upgrade)).copied().unwrap_or(0);
        by_level + u32::from(by_upgrade)
    }

    /// The highest effective level of a kind for a card at `upgrade` (the band holding it, else the last; 0 without
    /// bands).
    #[must_use]
    pub fn level_cap(&self, upgrade: u8) -> u8 {
        let bands = &self.doc.free_points.level_cap;
        bands
            .iter()
            .find(|band| upgrade <= band.up_to_upgrade)
            .or_else(|| bands.last())
            .map_or(0, |band| band.level)
    }

    /// The level `points` spent on `kind` buy (before the sheet's `sp_points.*` and the cap).
    #[must_use]
    pub fn level_of(&self, kind: PointKind, points: u16) -> u32 {
        Tier::level(self.doc.costs.get(kind), points)
    }

    /// The value an effective `level` of `kind` gives (`[effects]`: damage, defence, element, HP and MP percent).
    #[must_use]
    pub fn effect_of(&self, kind: PointKind, level: u16) -> i64 {
        Tier::value(self.doc.effects.get(kind), level)
    }

    /// The cost table of a kind.
    #[must_use]
    pub fn costs(&self, kind: PointKind) -> &[Tier] {
        self.doc.costs.get(kind)
    }

    /// The effect table of a kind.
    #[must_use]
    pub fn effects(&self, kind: PointKind) -> &[Tier] {
        self.doc.effects.get(kind)
    }

    /// The bonuses of a kind, by rising level; those at or below an effective level add up.
    #[must_use]
    pub fn bonuses(&self, kind: PointKind) -> &[LevelBonus] {
        self.doc.bonuses.get(kind)
    }

    /// `[experience]`.
    #[must_use]
    pub const fn experience(&self) -> &SpecialistExperience {
        &self.doc.experience
    }

    /// The experience a card of `level` on `table` needs for the next level; none at the highest level.
    #[must_use]
    pub fn level_xp(&self, table: XpTable, level: u8) -> Option<u64> {
        let experience = &self.doc.experience;
        if level == 0 || level >= experience.max_level {
            return None;
        }
        let values = match table {
            XpTable::Normal => &experience.normal,
            XpTable::Fun => &experience.fun,
            XpTable::SideJob => &experience.side_job,
        };
        values.get(usize::from(level) - 1).copied()
    }

    /// The multiplier of the experience a card of `level` gains (1 above the bands).
    #[must_use]
    pub fn low_level_times(&self, level: u8) -> u8 {
        self.doc
            .experience
            .low_level
            .iter()
            .find(|band| level <= band.up_to_level)
            .map_or(1, |band| band.times)
    }

    /// The percent of its job experience the character keeps while transformed with a card of `level`.
    #[must_use]
    pub const fn character_job_percent(&self, level: u8) -> u8 {
        let experience = &self.doc.experience;
        if level < experience.character_job_from_level {
            0
        } else {
            experience.character_job_percent
        }
    }

    /// The buffs of a wings design (none for 0 or a design without a row).
    pub fn wings(&self, design: u8) -> impl ExactSizeIterator<Item = CardId> + '_ {
        let cards = self
            .doc
            .wings
            .binary_search_by_key(&design, |wings| wings.design)
            .map_or(&[][..], |at| &self.doc.wings[at].cards[..]);
        cards.iter().map(|&card| CardId::new(card))
    }

    /// Every wings design, by design.
    #[must_use]
    pub fn all_wings(&self) -> &[Wings] {
        &self.doc.wings
    }

    /// The buff cards a transformed player's card gives while it stays transformed: its wings design's (D114), its
    /// upgrade's buff (+18 to +20) and, at the blessing's upgrade, the blessing of its gem's element (`gem`: 0 for
    /// none). D139.
    pub fn transformed_cards(&self, design: u8, upgrade: u8, gem: u8) -> impl Iterator<Item = CardId> + '_ {
        self.wings(design)
            .chain(self.cards.upgrade_buff(upgrade))
            .chain(self.cards.blessing_card(upgrade, gem))
    }

    /// The card upgrade, perfection, upgrade buffs, blessing and wings looks (format 5).
    #[must_use]
    pub const fn cards(&self) -> &CardUpgrades {
        &self.cards
    }

    /// Every item the card tables name, with its field (for the whole-content check).
    #[must_use]
    pub fn card_items(&self) -> Vec<(&'static str, u32)> {
        let mut out = Vec::new();
        self.cards.items(&mut out);
        out
    }

    /// Every buff card the card tables name, with its field (for the whole-content check).
    pub fn card_buffs(&self) -> impl Iterator<Item = (&'static str, u16)> + '_ {
        self.cards.cards()
    }

    /// The document, as checked (for writing it back).
    #[must_use]
    pub const fn doc(&self) -> &SpecialistsDoc {
        &self.doc
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        let doc = &self.doc;
        let tiers = |table: &ByPointKind<Vec<Tier>>| {
            PointKind::ALL
                .iter()
                .map(|&kind| table.get(kind).capacity() * size_of::<Tier>())
                .sum::<usize>()
        };
        let bonuses = PointKind::ALL
            .iter()
            .map(|&kind| doc.bonuses.get(kind).capacity() * size_of::<LevelBonus>())
            .sum::<usize>();
        let experience = &doc.experience;
        doc.points.no_drain_cards.capacity() * size_of::<u16>()
            + doc.free_points.by_upgrade.capacity() * size_of::<u16>()
            + doc.free_points.level_cap.capacity() * size_of::<UpgradeCap>()
            + tiers(&doc.costs)
            + tiers(&doc.effects)
            + bonuses
            + (experience.normal.capacity() + experience.fun.capacity() + experience.side_job.capacity())
                * size_of::<u64>()
            + experience.low_level.capacity() * size_of::<LevelTimes>()
            + doc.wings.capacity() * size_of::<Wings>()
            + doc
                .wings
                .iter()
                .map(|wings| wings.cards.capacity() * size_of::<u16>())
                .sum::<usize>()
            // The card tables are held twice: as written in the document (for writing it back) and checked.
            + 2 * self.cards.heap_bytes()
    }

    /// The document checked: every timing and pool above 0 (the timings within [`MAX_TIMING_MS`]); the free points
    /// for every upgrade from +0 to +15 at least, at most +20, never falling; the cap bands rising, each cap 1 to 255;
    /// each cost and effect table 1 row at least, its `up_to` rising, its bases never falling, a cost table's steps
    /// above 0; each kind's bonuses by rising level; each experience table [`MAX_CARD_LEVEL`]` − 1` values above 0
    /// for `max_level` 2 to [`MAX_CARD_LEVEL`]; the low-level bands rising with multipliers above 0; the
    /// character's percent 0 to 100; the wings designs above 0, each once, each with a card (whether the cards exist
    /// is the whole-content check).
    pub fn check(doc: &SpecialistsDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let mut range = |field: &'static str, value: i64, least: i64, most: i64| {
            if !(least..=most).contains(&value) {
                problems.push(Problem::new(
                    location.field(field),
                    Reason::OutOfRange { value, least, most },
                ));
            }
        };
        let transform = &doc.transform;
        for (field, value) in [
            ("transform.bar_ms", transform.bar_ms),
            ("transform.cooldown_ms", transform.cooldown_ms),
            ("transform.after_skill_ms", transform.after_skill_ms),
            ("transform.turn_back_after_skill_ms", transform.turn_back_after_skill_ms),
            ("points.drain_interval_ms", doc.points.drain_interval_ms),
            ("points.drain_window_ms", doc.points.drain_window_ms),
            ("points.show_interval_ms", doc.points.show_interval_ms),
        ] {
            range(field, i64::from(value), 1, i64::from(MAX_TIMING_MS));
        }
        for (field, value) in [
            ("points.max_normal", doc.points.max_normal),
            ("points.max_additional", doc.points.max_additional),
        ] {
            range(field, i64::from(value), 1, i64::from(u32::MAX));
        }
        let free = &doc.free_points;
        range(
            "free_points.by_upgrade",
            i64::try_from(free.by_upgrade.len()).unwrap_or(i64::MAX),
            16,
            i64::from(MAX_UPGRADE) + 1,
        );
        if free.by_upgrade.windows(2).any(|pair| pair[1] < pair[0]) {
            range("free_points.by_upgrade", 0, 1, 0);
        }
        if free.level_cap.is_empty() {
            problems.push(Problem::new(location.field("free_points.level_cap"), Reason::Missing));
        }
        let mut below: Option<u8> = None;
        for band in &free.level_cap {
            if band.level == 0 {
                problems.push(Problem::new(location.field("free_points.level_cap"), Reason::Zero));
            }
            if let Some(below) = below
                && band.up_to_upgrade <= below
            {
                let reason = Reason::OutOfRange {
                    value: i64::from(band.up_to_upgrade),
                    least: i64::from(below) + 1,
                    most: i64::from(u8::MAX),
                };
                problems.push(Problem::new(location.field("free_points.level_cap"), reason));
            }
            below = Some(band.up_to_upgrade);
        }
        for kind in PointKind::ALL {
            tiers(problems, location, "costs", kind, doc.costs.get(kind), true);
            tiers(problems, location, "effects", kind, doc.effects.get(kind), false);
            let mut below: Option<u8> = None;
            for bonus in doc.bonuses.get(kind) {
                if below.is_some_and(|below| bonus.level <= below) {
                    let reason = Reason::OutOfRange {
                        value: i64::from(bonus.level),
                        least: below.map_or(0, |below| i64::from(below) + 1),
                        most: i64::from(u8::MAX),
                    };
                    problems.push(Problem::new(location.field(bonus_field(kind)), reason));
                }
                below = Some(bonus.level);
            }
        }
        let experience = &doc.experience;
        let mut range = |field: &'static str, value: i64, least: i64, most: i64| {
            if !(least..=most).contains(&value) {
                problems.push(Problem::new(
                    location.field(field),
                    Reason::OutOfRange { value, least, most },
                ));
            }
        };
        range(
            "experience.max_level",
            i64::from(experience.max_level),
            2,
            i64::from(MAX_CARD_LEVEL),
        );
        let need = i64::from(experience.max_level.saturating_sub(1));
        for (field, table) in [
            ("experience.normal", &experience.normal),
            ("experience.fun", &experience.fun),
            ("experience.side_job", &experience.side_job),
        ] {
            range(
                field,
                i64::try_from(table.len()).unwrap_or(i64::MAX),
                need,
                i64::from(MAX_CARD_LEVEL),
            );
            if table.contains(&0) {
                range(field, 0, 1, i64::MAX);
            }
        }
        range(
            "experience.character_job_percent",
            i64::from(experience.character_job_percent),
            0,
            100,
        );
        let mut below: Option<u8> = None;
        for band in &experience.low_level {
            if band.times == 0 {
                range("experience.low_level", 0, 1, i64::from(u8::MAX));
            }
            if let Some(below) = below
                && band.up_to_level <= below
            {
                range(
                    "experience.low_level",
                    i64::from(band.up_to_level),
                    i64::from(below) + 1,
                    i64::from(u8::MAX),
                );
            }
            below = Some(band.up_to_level);
        }
        let mut wings = doc.wings.clone();
        wings.sort_by_key(|wings| wings.design);
        for (at, row) in wings.iter().enumerate() {
            if row.design == 0 {
                problems.push(Problem::new(location.field("wings.design"), Reason::Zero));
            }
            if at > 0 && wings[at - 1].design == row.design {
                let reason = Reason::Duplicate {
                    kind: ContentKind::Specialists,
                    id: u32::from(row.design),
                };
                problems.push(Problem::new(location.field("wings.design"), reason));
            }
            if row.cards.is_empty() {
                problems.push(Problem::new(location.field("wings.cards"), Reason::Missing));
            }
        }
        let mut cards = CardUpgrades {
            card_group: doc.card_group.clone(),
            upgrade: doc.upgrade.clone(),
            free_scroll: doc.free_scroll.clone(),
            sigil: doc.sigil,
            revival: doc.revival.clone(),
            perfection: doc.perfection.clone(),
            perfection_weights: doc.perfection_weights,
            perfection_effects: doc.perfection_effects,
            stones: doc.stones.clone(),
            upgrade_buff: doc.upgrade_buff.clone(),
            blessing: doc.blessing.clone(),
            wings_item: doc.wings_item.clone(),
            wings_look: doc.wings_look.clone(),
        };
        cards.check(location, problems);
        if problems.len() != before {
            return None;
        }
        let mut doc = doc.clone();
        doc.wings = wings;
        Some(Self {
            present: true,
            doc,
            cards,
        })
    }
}

/// The field name of a kind's bonuses.
const fn bonus_field(kind: PointKind) -> &'static str {
    match kind {
        PointKind::Attack => "bonuses.attack",
        PointKind::Defence => "bonuses.defence",
        PointKind::Element => "bonuses.element",
        PointKind::HpMp => "bonuses.hp_mp",
    }
}

/// The field name of a kind's tiered table.
const fn tier_field(table: &'static str, kind: PointKind) -> &'static str {
    match (table.as_bytes()[0], kind) {
        (b'c', PointKind::Attack) => "costs.attack",
        (b'c', PointKind::Defence) => "costs.defence",
        (b'c', PointKind::Element) => "costs.element",
        (b'c', PointKind::HpMp) => "costs.hp_mp",
        (_, PointKind::Attack) => "effects.attack",
        (_, PointKind::Defence) => "effects.defence",
        (_, PointKind::Element) => "effects.element",
        (_, PointKind::HpMp) => "effects.hp_mp",
    }
}

/// A tiered table: a row at least, `up_to` rising, `from` at most `up_to`, the bases never falling; a cost table's
/// steps above 0.
fn tiers(
    problems: &mut Vec<Problem>,
    location: &Location,
    table: &'static str,
    kind: PointKind,
    rows: &[Tier],
    cost: bool,
) {
    let field = tier_field(table, kind);
    if rows.is_empty() {
        problems.push(Problem::new(location.field(field), Reason::Missing));
    }
    let mut previous: Option<&Tier> = None;
    for row in rows {
        if cost && row.step == 0 {
            problems.push(Problem::new(location.field(field), Reason::Zero));
        }
        if row.from > row.up_to {
            let reason = Reason::OutOfRange {
                value: i64::from(row.from),
                least: 0,
                most: i64::from(row.up_to),
            };
            problems.push(Problem::new(location.field(field), reason));
        }
        if let Some(previous) = previous {
            if row.up_to <= previous.up_to {
                let reason = Reason::OutOfRange {
                    value: i64::from(row.up_to),
                    least: i64::from(previous.up_to) + 1,
                    most: i64::from(u16::MAX),
                };
                problems.push(Problem::new(location.field(field), reason));
            }
            if row.base < previous.base {
                let reason = Reason::OutOfRange {
                    value: i64::from(row.base),
                    least: i64::from(previous.base),
                    most: i64::from(u32::MAX),
                };
                problems.push(Problem::new(location.field(field), reason));
            }
        }
        previous = Some(row);
    }
}

const fn is_zero(value: &u16) -> bool {
    *value == 0
}

const fn is_zero_u32(value: &u32) -> bool {
    *value == 0
}
