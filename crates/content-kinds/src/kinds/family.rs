//! The `family rules` kind: founding, members, texts, history, family experience and levels, and what each upgrade
//! bought from Salim gives (`families.toml`; decisions D163, D168 of `docs/plan/phase-8.md`). Server data: the levels,
//! the founding rules and the upgrades' values converted once from the reference data (`importer social-data`), the
//! rest written by hand from the reference servers' code and the client's texts (D69's rule: then ours). The upgrade
//! items themselves (their price, family level and prerequisite) are the client's `Item.dat` rows
//! ([`FamilyUpgradeItem`] on an item). Each value's meaning and source is in `docs/spec/content/format.md` §2,
//! "families".
//!
//! When the content has no `families.toml` the rules are [`FamilyRules::default`]: the official values this module's
//! documents list, with [`FamilyRules::is_present`] false.

use crate::kinds::cost::{check_range, check_rising};
use crate::kinds::social::{MAX_CHAT_CHARS, MAX_GROUP_MEMBERS, positive_within};
use crate::problem::{Location, Problem, Reason};
use ids::ItemVnum;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The highest family level a table may have (a level is a byte on the wire: `ginfo`, `gidx`).
pub const MAX_FAMILY_LEVEL: usize = 255;

/// The longest rejoin cooldown: a year, in hours.
pub const MAX_REJOIN_HOURS: u16 = 8_760;

/// The most a percent upgrade may give (attack and defence, food, teleport cost, potions).
pub const MAX_UPGRADE_PERCENT: u16 = 100;

/// The most slots a family warehouse may have (the client's warehouse window pages; a bound, not an official number).
pub const MAX_WAREHOUSE_SLOTS: u16 = 500;

/// What a family upgrade improves: the client's `Item.dat` `DATA[2]` code of the upgrade items 9679–9697 (reference
/// servers: `FamilyUpgradeType`, read from the same position).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum FamilyUpgradeKind {
    /// Attack and defence of the members and their companions, in percent (code 0).
    AttackDefence,
    /// The food and snack regeneration, in percent (code 1).
    Food,
    /// The cost of teleports and ships, lowered by a percent (code 2; the reference subtracts the value as gold:
    /// `docs/spec/content/format.md` open question).
    Teleport,
    /// The potion regeneration, in percent (code 3).
    Potion,
    /// The warehouse's slots (code 4).
    Warehouse,
    /// The member capacity (code 5).
    Members,
}

impl FamilyUpgradeKind {
    /// Every kind, in code order.
    pub const ALL: [Self; 6] = [
        Self::AttackDefence,
        Self::Food,
        Self::Teleport,
        Self::Potion,
        Self::Warehouse,
        Self::Members,
    ];

    /// The kind of the client's code (`Item.dat` `DATA[2]`).
    #[must_use]
    pub const fn from_code(code: i64) -> Option<Self> {
        match code {
            0 => Some(Self::AttackDefence),
            1 => Some(Self::Food),
            2 => Some(Self::Teleport),
            3 => Some(Self::Potion),
            4 => Some(Self::Warehouse),
            5 => Some(Self::Members),
            _ => None,
        }
    }

    /// Its name in `families.toml`.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::AttackDefence => "attack_defence",
            Self::Food => "food",
            Self::Teleport => "teleport",
            Self::Potion => "potion",
            Self::Warehouse => "warehouse",
            Self::Members => "members",
        }
    }

    /// Whether its value is a percent (at most [`MAX_UPGRADE_PERCENT`]).
    #[must_use]
    pub const fn is_percent(self) -> bool {
        !matches!(self, Self::Warehouse | Self::Members)
    }
}

/// What an upgrade item of the client is (`Item.dat` `INDEX 1 4`, `DATA` = `[minFamilyLevel, previousVnum, type,
/// level]`; `importer game-data` keeps it on the items 9679–9697): `{ min_family_level = 6, requires = 9679, kind =
/// "attack_defence", level = 2 }`.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct FamilyUpgradeItem {
    /// The family level from which the head may buy it.
    pub min_family_level: u8,
    /// The upgrade bought before it (the same kind, one level below); none at level 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub requires: Option<u32>,
    /// What it improves.
    pub kind: FamilyUpgradeKind,
    /// Its level, from 1 (the client counts from 0).
    pub level: u8,
}

impl FamilyUpgradeItem {
    /// The upgrade bought before it.
    #[must_use]
    pub fn requires(&self) -> Option<ItemVnum> {
        self.requires.map(ItemVnum::new)
    }
}

/// `families.toml` as written: every section and value required. Its default is the official values.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FamilyRulesDoc {
    /// The head's eggs that change the family's faction (`guri 750`, a Phase 8 seam: 1626, 1627).
    pub faction_eggs: Vec<u32>,
    /// `[create]`.
    pub create: FamilyCreate,
    /// `[members]`.
    pub members: FamilyMembers,
    /// `[texts]`.
    pub texts: FamilyTexts,
    /// `[history]`.
    pub history: FamilyHistory,
    /// `[experience]`.
    pub experience: FamilyExperience,
    /// `[[upgrade]]`: what each level of each upgrade gives.
    pub upgrade: Vec<FamilyUpgrade>,
}

/// `[create]`: founding a family at Mimi Mentor (research 2 §1.2: the client's texts; the reference configuration).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FamilyCreate {
    /// The gold the founder pays (200,000).
    pub fee: u64,
    /// How many party members found it together, the founder included (3).
    pub party_size: u8,
    /// The shortest name (3).
    pub name_min_chars: u8,
    /// The longest name (20).
    pub name_max_chars: u8,
}

impl Default for FamilyCreate {
    fn default() -> Self {
        Self {
            fee: 200_000,
            party_size: 3,
            name_min_chars: 3,
            name_max_chars: 20,
        }
    }
}

/// `[members]`: ranks and capacity (research 2 §1.2, §1.7).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FamilyMembers {
    /// The members a family takes without a members upgrade (50: the reference's code, and Salim's buttons' totals).
    pub base_capacity: u16,
    /// The most deputies (2).
    pub max_deputies: u8,
    /// How long a member who left waits before joining another family, in hours (24; owner question 6).
    pub rejoin_cooldown_hours: u16,
}

impl Default for FamilyMembers {
    fn default() -> Self {
        Self {
            base_capacity: 50,
            max_deputies: 2,
            rejoin_cooldown_hours: 24,
        }
    }
}

/// `[texts]`: the family's texts (the references' handlers).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FamilyTexts {
    /// The notice (`%Notice`), cut to this many characters (50).
    pub notice_max_chars: u16,
    /// The quote of the day (`today_cts`) (50).
    pub today_max_chars: u16,
    /// A family shout (`%Familyshout`) (50).
    pub shout_max_chars: u16,
    /// The level a member needs to write the quote of the day (30).
    pub today_min_level: u8,
}

impl Default for FamilyTexts {
    fn default() -> Self {
        Self {
            notice_max_chars: 50,
            today_max_chars: 50,
            shout_max_chars: 50,
            today_min_level: 30,
        }
    }
}

/// `[history]`: how many entries the histories keep (D163, D164: the newest 200).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FamilyHistory {
    /// The family history (`ghis`) (200).
    pub max_entries: u16,
    /// The warehouse history (`fslog_stc`) (200).
    pub max_warehouse_entries: u16,
}

impl Default for FamilyHistory {
    fn default() -> Self {
        Self {
            max_entries: 200,
            max_warehouse_entries: 200,
        }
    }
}

/// `[experience]`: family experience (FXP) and levels (research 2 §1.7).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FamilyExperience {
    /// The least FXP of family level `n`, from level 1 (0): rising.
    pub levels: Vec<u64>,
    /// A member's level-up gives FXP above this level ... (20)
    pub level_up_above_level: u8,
    /// ... at every multiple of this (10) ...
    pub level_up_step: u8,
    /// ... the new level times this (20).
    pub level_up_factor: u32,
    /// A hero level-up gives the new hero level times this (20).
    pub hero_level_up_factor: u32,
}

impl Default for FamilyExperience {
    fn default() -> Self {
        Self {
            levels: vec![
                0, 100_000, 220_000, 370_000, 560_000, 840_000, 1_260_000, 1_900_000, 2_850_000, 4_270_000, 6_110_000,
                8_360_000, 11_160_000, 14_870_000, 19_680_000, 25_900_000, 34_420_000, 46_510_000, 64_250_000,
                89_550_000,
            ],
            level_up_above_level: 20,
            level_up_step: 10,
            level_up_factor: 20,
            hero_level_up_factor: 20,
        }
    }
}

/// `[[upgrade]]`: what an upgrade's level gives: `{ kind = "attack_defence", level = 1, value = 1 }`.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FamilyUpgrade {
    /// What it improves.
    pub kind: FamilyUpgradeKind,
    /// Its level, from 1.
    pub level: u8,
    /// What it gives: a percent, a number of slots or the member capacity.
    pub value: u16,
}

impl Default for FamilyRulesDoc {
    fn default() -> Self {
        Self {
            faction_eggs: vec![1626, 1627],
            create: FamilyCreate::default(),
            members: FamilyMembers::default(),
            texts: FamilyTexts::default(),
            history: FamilyHistory::default(),
            experience: FamilyExperience::default(),
            upgrade: default_upgrades(),
        }
    }
}

/// The reference configuration's upgrade values (research 2 §1.7; the client's descriptions agree where they give a
/// number).
fn default_upgrades() -> Vec<FamilyUpgrade> {
    let rows: [(FamilyUpgradeKind, &[u16]); 6] = [
        (FamilyUpgradeKind::AttackDefence, &[1, 2, 4, 6, 8, 10]),
        (FamilyUpgradeKind::Food, &[5, 10, 15]),
        (FamilyUpgradeKind::Teleport, &[25, 50, 75]),
        (FamilyUpgradeKind::Potion, &[5, 10, 15]),
        (FamilyUpgradeKind::Warehouse, &[21, 49]),
        (FamilyUpgradeKind::Members, &[70, 100]),
    ];
    rows.into_iter()
        .flat_map(|(kind, values)| {
            values
                .iter()
                .zip(1..)
                .map(move |(&value, level)| FamilyUpgrade { kind, level, value })
        })
        .collect()
}

/// The family rules, checked ([`crate::reload::ContentPart::FamilyRules`]). The official values when the content has
/// no `families.toml` ([`FamilyRules::is_present`] false).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct FamilyRules {
    present: bool,
    /// The document, its upgrades sorted by kind and level.
    doc: FamilyRulesDoc,
}

impl FamilyRules {
    /// Whether the content has `families.toml`.
    #[must_use]
    pub const fn is_present(&self) -> bool {
        self.present
    }

    /// The document, as checked (the upgrades sorted by kind and level).
    #[must_use]
    pub const fn doc(&self) -> &FamilyRulesDoc {
        &self.doc
    }

    /// `[create]`.
    #[must_use]
    pub const fn create(&self) -> &FamilyCreate {
        &self.doc.create
    }

    /// `[members]`.
    #[must_use]
    pub const fn members(&self) -> &FamilyMembers {
        &self.doc.members
    }

    /// `[texts]`.
    #[must_use]
    pub const fn texts(&self) -> &FamilyTexts {
        &self.doc.texts
    }

    /// `[history]`.
    #[must_use]
    pub const fn history(&self) -> &FamilyHistory {
        &self.doc.history
    }

    /// `[experience]`.
    #[must_use]
    pub const fn experience(&self) -> &FamilyExperience {
        &self.doc.experience
    }

    /// The faction eggs.
    pub fn faction_eggs(&self) -> impl Iterator<Item = ItemVnum> + '_ {
        self.doc.faction_eggs.iter().map(|&item| ItemVnum::new(item))
    }

    /// The highest family level (the length of the level table).
    #[must_use]
    pub fn max_level(&self) -> u8 {
        u8::try_from(self.doc.experience.levels.len()).unwrap_or(u8::MAX)
    }

    /// The family level of `experience` FXP: the highest whose least FXP it reaches (1 at least).
    #[must_use]
    pub fn level_of(&self, experience: u64) -> u8 {
        let reached = self.doc.experience.levels.partition_point(|&least| least <= experience);
        u8::try_from(reached.max(1)).unwrap_or(u8::MAX)
    }

    /// The least FXP of `level` and of the next level (none at the highest): `ginfo` shows the FXP within the level
    /// over the level's span.
    #[must_use]
    pub fn level_span(&self, level: u8) -> Option<(u64, Option<u64>)> {
        let levels = &self.doc.experience.levels;
        let at = usize::from(level.checked_sub(1)?);
        let least = *levels.get(at)?;
        Some((least, levels.get(at + 1).copied()))
    }

    /// The FXP a member's level-up to `level` gives: above `level_up_above_level` at every multiple of
    /// `level_up_step`, `level × level_up_factor`; else none (reference servers: the level-up handler).
    #[must_use]
    pub fn level_up_award(&self, level: u8) -> Option<u32> {
        let experience = &self.doc.experience;
        (level > experience.level_up_above_level && level.is_multiple_of(experience.level_up_step.max(1)))
            .then(|| u32::from(level).saturating_mul(experience.level_up_factor))
    }

    /// The FXP a hero level-up to `hero_level` gives.
    #[must_use]
    pub fn hero_level_up_award(&self, hero_level: u8) -> u32 {
        u32::from(hero_level).saturating_mul(self.doc.experience.hero_level_up_factor)
    }

    /// What `kind` at `level` gives; none without a row.
    #[must_use]
    pub fn upgrade_value(&self, kind: FamilyUpgradeKind, level: u8) -> Option<u16> {
        self.doc
            .upgrade
            .binary_search_by_key(&(kind, level), |row| (row.kind, row.level))
            .ok()
            .and_then(|at| self.doc.upgrade.get(at))
            .map(|row| row.value)
    }

    /// The upgrade rows, by kind and level.
    #[must_use]
    pub fn upgrades(&self) -> &[FamilyUpgrade] {
        &self.doc.upgrade
    }

    /// Every item the rules name, with its field (the whole-content check).
    pub fn items(&self) -> impl Iterator<Item = (&'static str, u32)> + '_ {
        self.doc.faction_eggs.iter().map(|&item| ("faction_eggs", item))
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.doc.faction_eggs.capacity() * size_of::<u32>()
            + self.doc.experience.levels.capacity() * size_of::<u64>()
            + self.doc.upgrade.capacity() * size_of::<FamilyUpgrade>()
    }

    /// The document checked: the fee within a signed 64-bit balance; a party of 1 to [`MAX_GROUP_MEMBERS`] with room
    /// for its deputies (`party_size − 1 ≤ max_deputies`); a name of 1 character at least, its least not above its
    /// most; every capacity, length and history above 0; the rejoin cooldown up to [`MAX_REJOIN_HOURS`]; the level
    /// table 1 to [`MAX_FAMILY_LEVEL`] levels, from 0 and rising; the level-up step above 0; each upgrade's kind and
    /// level once, each kind's levels 1, 2, ... with rising values above 0, a percent at most [`MAX_UPGRADE_PERCENT`],
    /// warehouse slots at most [`MAX_WAREHOUSE_SLOTS`], a member capacity above the base; each faction egg once.
    pub fn check(doc: &FamilyRulesDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let mut doc = doc.clone();
        let create = &doc.create;
        // The gold log stores `i64`.
        if i64::try_from(create.fee).is_err() {
            let reason = Reason::OutOfRange {
                value: i64::MAX,
                least: 0,
                most: i64::MAX,
            };
            problems.push(Problem::new(location.field("create.fee"), reason));
        }
        check_range(
            i64::from(create.party_size),
            1,
            i64::from(MAX_GROUP_MEMBERS),
            &location.field("create.party_size"),
            problems,
        );
        if create.name_min_chars == 0 {
            problems.push(Problem::new(location.field("create.name_min_chars"), Reason::Zero));
        }
        if create.name_min_chars > create.name_max_chars {
            let reason = Reason::Inverted {
                min: i64::from(create.name_min_chars),
                max: i64::from(create.name_max_chars),
            };
            problems.push(Problem::new(location.field("create.name_max_chars"), reason));
        }
        let members = &doc.members;
        if members.base_capacity == 0 {
            problems.push(Problem::new(location.field("members.base_capacity"), Reason::Zero));
        }
        // The founder's party members become deputies (research 2 §1.2).
        check_range(
            i64::from(members.max_deputies),
            i64::from(create.party_size.saturating_sub(1)),
            i64::from(u8::MAX),
            &location.field("members.max_deputies"),
            problems,
        );
        check_range(
            i64::from(members.rejoin_cooldown_hours),
            0,
            i64::from(MAX_REJOIN_HOURS),
            &location.field("members.rejoin_cooldown_hours"),
            problems,
        );
        let texts = &doc.texts;
        for (field, chars) in [
            ("texts.notice_max_chars", texts.notice_max_chars),
            ("texts.today_max_chars", texts.today_max_chars),
            ("texts.shout_max_chars", texts.shout_max_chars),
        ] {
            positive_within(i64::from(chars), i64::from(MAX_CHAT_CHARS), location, field, problems);
        }
        for (field, entries) in [
            ("history.max_entries", doc.history.max_entries),
            ("history.max_warehouse_entries", doc.history.max_warehouse_entries),
        ] {
            if entries == 0 {
                problems.push(Problem::new(location.field(field), Reason::Zero));
            }
        }
        let experience = &doc.experience;
        let at = location.field("experience.levels");
        check_range(
            i64::try_from(experience.levels.len()).unwrap_or(i64::MAX),
            1,
            MAX_FAMILY_LEVEL as i64,
            &at,
            problems,
        );
        if let Some(&first) = experience.levels.first() {
            check_range(i64::try_from(first).unwrap_or(i64::MAX), 0, 0, &at, problems);
        }
        check_rising(
            experience
                .levels
                .iter()
                .map(|&least| i64::try_from(least).unwrap_or(i64::MAX)),
            &at,
            problems,
        );
        if experience.level_up_step == 0 {
            problems.push(Problem::new(location.field("experience.level_up_step"), Reason::Zero));
        }
        doc.upgrade.sort_by_key(|row| (row.kind, row.level));
        let at = location.field("upgrade");
        for kind in FamilyUpgradeKind::ALL {
            let rows: Vec<&FamilyUpgrade> = doc.upgrade.iter().filter(|row| row.kind == kind).collect();
            for (row, expected) in rows.iter().zip(1_u8..) {
                if row.level != expected {
                    let reason = Reason::OutOfRange {
                        value: i64::from(row.level),
                        least: i64::from(expected),
                        most: i64::from(expected),
                    };
                    problems.push(Problem::new(at.clone(), reason));
                }
                let most = match kind {
                    FamilyUpgradeKind::Warehouse => MAX_WAREHOUSE_SLOTS,
                    FamilyUpgradeKind::Members => u16::MAX,
                    _ => MAX_UPGRADE_PERCENT,
                };
                let least = if kind == FamilyUpgradeKind::Members {
                    doc.members.base_capacity.saturating_add(1)
                } else {
                    1
                };
                check_range(i64::from(row.value), i64::from(least), i64::from(most), &at, problems);
            }
            check_rising(rows.iter().map(|row| row.value), &at, problems);
        }
        let at = location.field("faction_eggs");
        let mut seen = BTreeSet::new();
        for &egg in &doc.faction_eggs {
            if !seen.insert(egg) {
                problems.push(Problem::new(at.clone(), Reason::DuplicateName(format!("item {egg}"))));
            }
        }
        (problems.len() == before).then_some(Self { present: true, doc })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn check(doc: &FamilyRulesDoc) -> Result<FamilyRules, Vec<Problem>> {
        let mut problems = Vec::new();
        FamilyRules::check(doc, &Location::file("families.toml"), &mut problems).ok_or(problems)
    }

    fn official() -> FamilyRulesDoc {
        FamilyRulesDoc::default()
    }

    /// Source: the reference configuration's level table (research 2 §1.7): level 1 from 0, 2 from 100,000, 20 from
    /// 89,550,000 and up.
    #[test]
    fn a_familys_level_is_the_highest_whose_least_it_reaches() {
        let rules = check(&official()).unwrap();
        assert_eq!(rules.max_level(), 20);
        assert_eq!(rules.level_of(0), 1);
        assert_eq!(rules.level_of(99_999), 1);
        assert_eq!(rules.level_of(100_000), 2);
        assert_eq!(rules.level_of(89_549_999), 19);
        assert_eq!(rules.level_of(u64::MAX), 20);
        assert_eq!(rules.level_span(2), Some((100_000, Some(220_000))));
        assert_eq!(rules.level_span(20), Some((89_550_000, None)));
        assert_eq!(rules.level_span(0), None);
        assert_eq!(rules.level_span(21), None);
    }

    /// Source: reference servers, the level-up handler: `case > 20 when level % 10 == 0` gives `level × 20`.
    #[test]
    fn a_level_up_above_twenty_at_every_tenth_level_gives_twenty_times_the_level() {
        let rules = check(&official()).unwrap();
        assert_eq!(rules.level_up_award(20), None);
        assert_eq!(rules.level_up_award(25), None);
        assert_eq!(rules.level_up_award(30), Some(600));
        assert_eq!(rules.level_up_award(90), Some(1_800));
        assert_eq!(rules.hero_level_up_award(7), 140);
    }

    #[test]
    fn upgrades_are_looked_up_by_kind_and_level() {
        let rules = check(&official()).unwrap();
        assert_eq!(rules.upgrade_value(FamilyUpgradeKind::AttackDefence, 6), Some(10));
        assert_eq!(rules.upgrade_value(FamilyUpgradeKind::Members, 1), Some(70));
        assert_eq!(rules.upgrade_value(FamilyUpgradeKind::Warehouse, 3), None);
    }

    #[test]
    fn levels_must_rise_from_zero_and_upgrades_count_from_one() {
        let mut doc = official();
        doc.experience.levels = vec![5, 100, 100];
        doc.upgrade
            .retain(|row| !(row.kind == FamilyUpgradeKind::Food && row.level == 2));
        doc.upgrade.push(FamilyUpgrade {
            kind: FamilyUpgradeKind::Members,
            level: 3,
            value: 40,
        });
        let problems = check(&doc).unwrap_err();
        let fields: Vec<_> = problems.iter().map(|p| p.location.field.unwrap()).collect();
        assert_eq!(
            fields,
            [
                "experience.levels",
                "experience.levels",
                "upgrade",
                "upgrade",
                "upgrade"
            ],
            "{problems:?}"
        );
    }

    #[test]
    fn a_party_needs_room_for_its_deputies() {
        let mut doc = official();
        doc.members.max_deputies = 1;
        let problems = check(&doc).unwrap_err();
        assert_eq!(problems[0].location.field, Some("members.max_deputies"));
    }
}
