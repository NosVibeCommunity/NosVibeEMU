//! The `bazaar rules` kind: NosBazaar's medals, limits, fees, pages, throttles and search categories (`bazaar.toml`;
//! decisions D167, D168 of `docs/plan/phase-8.md`). Server data: the limits, page size and throttles converted once
//! from the reference data (`importer social-data`), the rest written from the client's texts and fee computation and
//! the reference servers' code and enums (D69's rule: then ours). Each value's meaning and source is in
//! `docs/spec/content/format.md` §2, "bazaar".
//!
//! When the content has no `bazaar.toml` the rules are [`BazaarRules::default`]: the official values this module's
//! documents list, with [`BazaarRules::is_present`] false.

use crate::kinds::cost::{RATE_UNIT, check_range, check_rising};
use crate::kinds::item::{ItemAttributes, ItemStats, Sex};
use crate::problem::{Location, Problem, Reason};
use ids::{Class, EquipSlot, ItemKind, ItemVnum};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The most durations a tier offers: `c_reg`'s duration field is 1 to 4 (research 3 §B3).
pub const MAX_DURATIONS: usize = 4;

/// The longest throttle: a minute, in milliseconds.
pub const MAX_THROTTLE_MS: u32 = 60_000;

/// `bazaar.toml` as written: every value required but `expired_storage_days`. Its default is the official values.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BazaarRulesDoc {
    /// Listings per page of a search (`c_blist`) and of one's own (`c_slist`) (30).
    pub page_size: u8,
    /// The least time between two requests that change or search the bazaar, in milliseconds (1,000).
    pub request_throttle_ms: u32,
    /// The least time between two `c_slist`, in milliseconds (3,000).
    pub list_throttle_ms: u32,
    /// Whether unbound specialist cards may be listed (true; owner question 4: the client has a Specialist category).
    pub allow_specialist_cards: bool,
    /// How many days after its end an expired or sold listing is kept for its seller; none: until claimed (owner
    /// question 5).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub expired_storage_days: Option<u16>,
    /// `[without_medal]`.
    pub without_medal: BazaarTier,
    /// `[with_medal]`.
    pub with_medal: BazaarTier,
    /// `[[medal]]`: the NosMerchant Medals.
    pub medal: Vec<Medal>,
    /// `[[category]]`: the search categories and their subcategories (`c_blist`'s second and third fields).
    pub category: Vec<BazaarCategory>,
}

/// `[without_medal]`, `[with_medal]`: what a seller may list, and what it costs (research 3 §B3).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BazaarTier {
    /// The most listings at once (30; 100 with a medal: the client's text 11840).
    pub max_listings: u16,
    /// The most items one listing holds (999).
    pub max_amount: u16,
    /// The highest price per item (1,000,000; none with a medal).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_unit_price: Option<u64>,
    /// The highest price of a whole listing (100,000,000: the client's text 3464; 1,000,000,000 with a medal).
    pub max_total_price: u64,
    /// The durations offered, in days, by `c_reg`'s duration code (code 1 the first): `[1]`; `[1, 7, 15, 30]` with a
    /// medal.
    pub durations: Vec<u16>,
    /// The sale fee, in percent of the sold total, taken at claim (5; 0 with a medal: the client's text 3454).
    pub sale_fee_percent: u8,
    /// The listing fee (the client computes it too and sends it: [`ListingFee`]).
    pub listing_fee: ListingFee,
}

/// The listing fee: `clamp(floor(⌊total / step⌋ × step × (days if per_day else 1) × rate / 10,000), min, max)` (the
/// client's own computation, which a listing's `c_reg` must match: research 3 §B3). Without a medal: rate 50, step 1,
/// once, from 500 to 100,000 (500 up to a total of 100,000, 100,000 from 20,000,000, else half a percent); with a
/// medal: rate 5, step 2,000, per day, from 50 to 10,000.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ListingFee {
    /// In parts of 10,000 of the total, at most [`RATE_UNIT`].
    pub rate: u16,
    /// The total is rounded down to a multiple of this first; above 0.
    pub step: u32,
    /// Whether the fee is per day of the listing's duration.
    pub per_day: bool,
    /// The least fee.
    pub min: u64,
    /// The most fee.
    pub max: u64,
}

impl ListingFee {
    /// The fee of a listing worth `total` for `days`.
    #[must_use]
    pub fn of(&self, total: u64, days: u16) -> u64 {
        let step = u128::from(self.step.max(1));
        let total = u128::from(total) / step * step;
        let days = if self.per_day { u128::from(days) } else { 1 };
        let fee = total * days * u128::from(self.rate) / u128::from(RATE_UNIT);
        u64::try_from(fee)
            .unwrap_or(u64::MAX)
            .clamp(self.min, self.max.max(self.min))
    }
}

/// What a medal is: gold or silver (the reference's item effects 1003 and 1004; `wopen 32`'s medal field 2 and 1).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum MedalTier {
    /// Silver (`wopen 32 1`).
    Silver,
    /// Gold (`wopen 32 2`).
    Gold,
}

impl MedalTier {
    /// Its code in `wopen 32 <medal> <hours>`.
    #[must_use]
    pub const fn code(self) -> u8 {
        match self {
            Self::Silver => 1,
            Self::Gold => 2,
        }
    }

    /// The item use effect a medal of the tier is used through (reference servers, the medal item handlers: 1003
    /// gold, 1004 silver). `Item.dat` gives the medal items none, so the inventory dispatches an item `[[medal]]`
    /// lists without a use effect as its tier's.
    #[must_use]
    pub const fn use_effect(self) -> i32 {
        match self {
            Self::Silver => 1004,
            Self::Gold => 1003,
        }
    }
}

/// `[[medal]]`: a NosMerchant Medal item: `{ item = 5060, days = 30, tier = "gold" }`. `Item.dat` holds neither its
/// duration nor its tier (`DATA` all 0): the reference's item reader sets them per item (research 3 §B2).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Medal {
    /// The item.
    pub item: u32,
    /// How many days using it gives.
    pub days: u16,
    /// Gold or silver.
    pub tier: MedalTier,
}

/// `[[category]]`: a search category and its subcategories (reference servers: the bazaar filter enums).
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BazaarCategory {
    /// Its code in `c_blist` (0, all, is implied).
    pub id: u8,
    /// Its name.
    pub name: String,
    /// Its subcategories (0, all, is implied).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub sub: Vec<BazaarSubCategory>,
}

/// A subcategory: `{ id = 2, name = "crusader" }`.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct BazaarSubCategory {
    /// Its code in `c_blist`.
    pub id: u8,
    /// Its name.
    pub name: String,
}

impl Default for BazaarRulesDoc {
    fn default() -> Self {
        Self {
            page_size: 30,
            request_throttle_ms: 1_000,
            list_throttle_ms: 3_000,
            allow_specialist_cards: true,
            expired_storage_days: None,
            without_medal: BazaarTier {
                max_listings: 30,
                max_amount: 999,
                max_unit_price: Some(1_000_000),
                max_total_price: 100_000_000,
                durations: vec![1],
                sale_fee_percent: 5,
                listing_fee: ListingFee {
                    rate: 50,
                    step: 1,
                    per_day: false,
                    min: 500,
                    max: 100_000,
                },
            },
            with_medal: BazaarTier {
                max_listings: 100,
                max_amount: 999,
                max_unit_price: None,
                max_total_price: 1_000_000_000,
                durations: vec![1, 7, 15, 30],
                sale_fee_percent: 0,
                listing_fee: ListingFee {
                    rate: 5,
                    step: 2_000,
                    per_day: true,
                    min: 50,
                    max: 10_000,
                },
            },
            medal: [
                (5060, 30, MedalTier::Gold),
                (9066, 30, MedalTier::Gold),
                (5061, 7, MedalTier::Silver),
                (9067, 7, MedalTier::Silver),
                (5062, 1, MedalTier::Silver),
                (9068, 1, MedalTier::Silver),
            ]
            .into_iter()
            .map(|(item, days, tier)| Medal { item, days, tier })
            .collect(),
            category: default_categories(),
        }
    }
}

/// The reference servers' bazaar filter enums (`BazaarCategoryFilterType` and the subfilters), as names.
fn default_categories() -> Vec<BazaarCategory> {
    let tree: [(u8, &str, &[&str]); 12] = [
        (
            1,
            "weapon",
            &["swordsman", "archer", "magician", "adventurer", "martial_artist"],
        ),
        (
            2,
            "armour",
            &["swordsman", "archer", "magician", "adventurer", "martial_artist"],
        ),
        (
            3,
            "equipment",
            &[
                "hat",
                "accessory",
                "gloves",
                "shoes",
                "costume",
                "costume_hat",
                "costume_weapon",
                "costume_wings",
                "costume_female",
                "costume_hat_female",
                "costume_male",
                "costume_hat_male",
            ],
        ),
        (4, "accessories", &["necklace", "ring", "bracelet", "fairy", "amulet"]),
        (5, "specialist", &[]),
        (6, "pet", &["empty_pet_bead", "pet_bead"]),
        (
            7,
            "partner",
            &[
                "empty_partner_bead",
                "partner_bead",
                "empty_card_holder",
                "close_attack",
                "remote_attack",
                "magic",
            ],
        ),
        (8, "shell", &["weapon", "clothing"]),
        (
            9,
            "main_item",
            &[
                "general_items",
                "material",
                "production_item",
                "special_items",
                "healing_potion",
                "event",
                "title",
            ],
        ),
        (
            10,
            "consumer_item",
            &[
                "food",
                "snack",
                "magic_item",
                "ingredients",
                "partner_item",
                "sale_item",
            ],
        ),
        (11, "miscellaneous", &[]),
        (12, "store_mount", &["empty_mount_bead", "mount_bead"]),
    ];
    // The specialist subcategories are numbered with gaps (31, 37, 38, 44, 45, 50, 51 are unused).
    let specialists: [(u8, &str); 52] = [
        (1, "empty_card_holder"),
        (2, "crusader"),
        (3, "berserker"),
        (4, "warrior"),
        (5, "ninja"),
        (6, "wild_keeper"),
        (7, "assassin"),
        (8, "destroyer"),
        (9, "ranger"),
        (10, "holy_mage"),
        (11, "dark_gunner"),
        (12, "red_magician"),
        (13, "blue_magician"),
        (14, "jajamaru"),
        (15, "chicken_costume"),
        (16, "pyjama"),
        (17, "pirate"),
        (18, "gladiator"),
        (19, "fire_cannoneer"),
        (20, "volcano"),
        (21, "battle_monk"),
        (22, "scout"),
        (23, "tide_lord"),
        (24, "death_reaper"),
        (25, "demon_hunter"),
        (26, "seer"),
        (27, "renegade"),
        (28, "avenging_angel"),
        (29, "archmage"),
        (30, "draconic_fist"),
        (32, "mystic_arts"),
        (33, "wedding_costume"),
        (34, "master_wolf"),
        (35, "demon_warrior"),
        (36, "angler"),
        (39, "chef"),
        (40, "waterfall_berserker"),
        (41, "sunchaser"),
        (42, "voodoo_priest"),
        (43, "flame_druid"),
        (46, "dragon_knight"),
        (47, "blaster"),
        (48, "gravity"),
        (49, "hydraulic_fist"),
        (52, "stone_breaker"),
        (53, "fog_hunter"),
        (54, "fire_storm"),
        (55, "thunderer"),
        (56, "achilles"),
        (57, "admiral_yi"),
        (58, "merlin"),
        (59, "thor"),
    ];
    let named = |(id, name): (u8, &str)| BazaarSubCategory {
        id,
        name: name.to_owned(),
    };
    tree.into_iter()
        .map(|(id, name, subs)| BazaarCategory {
            id,
            name: name.to_owned(),
            sub: if id == 5 {
                specialists.into_iter().map(named).collect()
            } else {
                subs.iter()
                    .copied()
                    .zip(1..)
                    .map(|(name, id)| named((id, name)))
                    .collect()
            },
        })
        .collect()
}

/// The field names of a tier's values, under its section.
struct TierFields {
    max_listings: &'static str,
    max_amount: &'static str,
    max_unit_price: &'static str,
    max_total_price: &'static str,
    durations: &'static str,
    sale_fee_percent: &'static str,
    listing_fee: &'static str,
}

macro_rules! tier_fields {
    ($section:literal) => {
        TierFields {
            max_listings: concat!($section, ".max_listings"),
            max_amount: concat!($section, ".max_amount"),
            max_unit_price: concat!($section, ".max_unit_price"),
            max_total_price: concat!($section, ".max_total_price"),
            durations: concat!($section, ".durations"),
            sale_fee_percent: concat!($section, ".sale_fee_percent"),
            listing_fee: concat!($section, ".listing_fee"),
        }
    };
}

/// The bazaar rules, checked ([`crate::reload::ContentPart::BazaarRules`]). The official values when the content has
/// no `bazaar.toml` ([`BazaarRules::is_present`] false).
#[derive(Debug, PartialEq, Eq)]
pub struct BazaarRules {
    present: bool,
    /// The document, its medals sorted by item and its categories by code.
    doc: BazaarRulesDoc,
}

impl Default for BazaarRules {
    fn default() -> Self {
        let mut doc = BazaarRulesDoc::default();
        doc.medal.sort_by_key(|medal| medal.item);
        Self { present: false, doc }
    }
}

impl BazaarRules {
    /// Whether the content has `bazaar.toml`.
    #[must_use]
    pub const fn is_present(&self) -> bool {
        self.present
    }

    /// The document, as checked (the medals sorted by item, the categories and subcategories by code).
    #[must_use]
    pub const fn doc(&self) -> &BazaarRulesDoc {
        &self.doc
    }

    /// The tier of a seller with or without a medal.
    #[must_use]
    pub const fn tier(&self, medal: bool) -> &BazaarTier {
        if medal {
            &self.doc.with_medal
        } else {
            &self.doc.without_medal
        }
    }

    /// The days of `c_reg`'s duration code (1 the first) in a tier; none for a code the tier does not offer.
    #[must_use]
    pub fn duration_days(&self, medal: bool, code: u8) -> Option<u16> {
        let at = usize::from(code.checked_sub(1)?);
        self.tier(medal).durations.get(at).copied()
    }

    /// The listing fee of a listing worth `total` for `days` ([`ListingFee::of`]).
    #[must_use]
    pub fn listing_fee(&self, medal: bool, total: u64, days: u16) -> u64 {
        self.tier(medal).listing_fee.of(total, days)
    }

    /// The sale fee of `sold_total` gold sold: its `sale_fee_percent`, rounded down (D167: of the sold total, not
    /// the reference's per-item fee times the sold share).
    #[must_use]
    pub fn sale_fee(&self, medal: bool, sold_total: u64) -> u64 {
        let fee = u128::from(sold_total) * u128::from(self.tier(medal).sale_fee_percent) / 100;
        u64::try_from(fee).unwrap_or(u64::MAX)
    }

    /// The medal an item is, if it is one.
    #[must_use]
    pub fn medal(&self, item: ItemVnum) -> Option<&Medal> {
        self.doc
            .medal
            .binary_search_by_key(&item.get(), |medal| medal.item)
            .ok()
            .and_then(|at| self.doc.medal.get(at))
    }

    /// A search category by its code.
    #[must_use]
    pub fn category(&self, id: u8) -> Option<&BazaarCategory> {
        self.doc
            .category
            .binary_search_by_key(&id, |category| category.id)
            .ok()
            .and_then(|at| self.doc.category.get(at))
    }

    /// The search keys of an item with these values ([`BazaarKeys`]): its category and subcategories by its kind
    /// (the subcategories' codes by name from the category tree), its level band, its rarity (a card's perfection)
    /// band and its upgrade band.
    ///
    /// Source: reference server, the bazaar search manager's categorisation (item type → category; class, slot,
    /// sex and specialist morph → subcategory) and its filters (level bands by tens, heroic items in the champion
    /// bands; a specialist card by its own level, a shell by its upgrade; rarity + 1; upgrade + 1 up to +15).
    #[must_use]
    pub fn search_keys(&self, stats: &ItemStats, attributes: &ItemAttributes, facts: ItemFacts) -> BazaarKeys {
        let (category, names) = category_of(stats, attributes);
        let sub = |name: Option<&str>| {
            name.and_then(|name| {
                self.category(category)?
                    .sub
                    .iter()
                    .find(|sub| sub.name == name)
                    .map(|sub| sub.id)
            })
            .unwrap_or(0)
        };
        let card = stats.kind == ItemKind::Specialist && !stats.specialist.is_some_and(|card| card.partner);
        let level = match stats.kind {
            ItemKind::Specialist if card => level_band(facts.card_level, false),
            ItemKind::Shell => level_band(facts.upgrade, false),
            _ => level_band(stats.level, stats.heroic),
        };
        let rarity = if card {
            match facts.perfection {
                0 => 0,
                count => count.div_ceil(10).min(10),
            }
        } else {
            u8::try_from(facts.rarity)
                .ok()
                .filter(|rarity| *rarity <= 8)
                .map_or(0, |rarity| rarity + 1)
        };
        let upgrade = if facts.upgrade <= 15 { facts.upgrade + 1 } else { 0 };
        BazaarKeys {
            category,
            subs: [sub(names[0]), sub(names[1])],
            level,
            rarity,
            upgrade,
        }
    }

    /// Every item the rules name, with its field (the whole-content check).
    pub fn items(&self) -> impl Iterator<Item = (&'static str, u32)> + '_ {
        self.doc.medal.iter().map(|medal| ("medal.item", medal.item))
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        let doc = &self.doc;
        (doc.without_medal.durations.capacity() + doc.with_medal.durations.capacity()) * size_of::<u16>()
            + doc.medal.capacity() * size_of::<Medal>()
            + doc.category.capacity() * size_of::<BazaarCategory>()
            + doc
                .category
                .iter()
                .map(|category| {
                    category.name.capacity()
                        + category.sub.capacity() * size_of::<BazaarSubCategory>()
                        + category.sub.iter().map(|sub| sub.name.capacity()).sum::<usize>()
                })
                .sum::<usize>()
    }

    /// The document checked: the page size and each tier's listings, amount and prices above 0; a unit price cap not
    /// above the total cap, every price within a signed 64-bit balance; 1 to [`MAX_DURATIONS`] durations above 0,
    /// rising; the sale fee at most 100 %; the listing fee's rate at most [`RATE_UNIT`], its step above 0, its least
    /// not above its most; the throttles at most [`MAX_THROTTLE_MS`]; each medal once, with days above 0; each
    /// category and subcategory code once and above 0, with a name.
    pub fn check(doc: &BazaarRulesDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let mut doc = doc.clone();
        if doc.page_size == 0 {
            problems.push(Problem::new(location.field("page_size"), Reason::Zero));
        }
        for (field, ms) in [
            ("request_throttle_ms", doc.request_throttle_ms),
            ("list_throttle_ms", doc.list_throttle_ms),
        ] {
            check_range(
                i64::from(ms),
                0,
                i64::from(MAX_THROTTLE_MS),
                &location.field(field),
                problems,
            );
        }
        if doc.expired_storage_days == Some(0) {
            problems.push(Problem::new(location.field("expired_storage_days"), Reason::Zero));
        }
        check_tier(&tier_fields!("without_medal"), &doc.without_medal, location, problems);
        check_tier(&tier_fields!("with_medal"), &doc.with_medal, location, problems);
        doc.medal.sort_by_key(|medal| medal.item);
        let at = location.field("medal");
        for pair in doc.medal.windows(2) {
            if let [first, second] = pair
                && first.item == second.item
            {
                problems.push(Problem::new(
                    at.clone(),
                    Reason::DuplicateName(format!("item {}", first.item)),
                ));
            }
        }
        if doc.medal.iter().any(|medal| medal.days == 0) {
            problems.push(Problem::new(at, Reason::Zero));
        }
        let at = location.field("category");
        let mut ids = BTreeSet::new();
        for category in &mut doc.category {
            if category.id == 0 || category.sub.iter().any(|sub| sub.id == 0) {
                problems.push(Problem::new(at.clone(), Reason::Zero));
            }
            if !ids.insert(category.id) {
                problems.push(Problem::new(
                    at.clone(),
                    Reason::DuplicateName(format!("category {}", category.id)),
                ));
            }
            if category.name.is_empty() || category.sub.iter().any(|sub| sub.name.is_empty()) {
                problems.push(Problem::new(at.clone(), Reason::Missing));
            }
            category.sub.sort_by_key(|sub| sub.id);
            for pair in category.sub.windows(2) {
                if let [first, second] = pair
                    && first.id == second.id
                {
                    let name = format!("category {} subcategory {}", category.id, first.id);
                    problems.push(Problem::new(at.clone(), Reason::DuplicateName(name)));
                }
            }
        }
        doc.category.sort_by_key(|category| category.id);
        (problems.len() == before).then_some(Self { present: true, doc })
    }
}

/// A tier's checks ([`BazaarRules::check`]).
fn check_tier(names: &TierFields, tier: &BazaarTier, location: &Location, problems: &mut Vec<Problem>) {
    let positive = [
        (names.max_listings, u64::from(tier.max_listings)),
        (names.max_amount, u64::from(tier.max_amount)),
        (names.max_total_price, tier.max_total_price),
        (names.max_unit_price, tier.max_unit_price.unwrap_or(1)),
    ];
    for (field, value) in positive {
        if value == 0 {
            problems.push(Problem::new(location.field(field), Reason::Zero));
        }
    }
    let total = i64::try_from(tier.max_total_price).unwrap_or(i64::MAX);
    if i64::try_from(tier.max_total_price).is_err() {
        let reason = Reason::OutOfRange {
            value: total,
            least: 1,
            most: i64::MAX - 1,
        };
        problems.push(Problem::new(location.field(names.max_total_price), reason));
    }
    if let Some(unit) = tier.max_unit_price
        && unit > tier.max_total_price
    {
        let reason = Reason::Inverted {
            min: i64::try_from(unit).unwrap_or(i64::MAX),
            max: total,
        };
        problems.push(Problem::new(location.field(names.max_unit_price), reason));
    }
    let at = location.field(names.durations);
    check_range(
        i64::try_from(tier.durations.len()).unwrap_or(i64::MAX),
        1,
        MAX_DURATIONS as i64,
        &at,
        problems,
    );
    if tier.durations.contains(&0) {
        problems.push(Problem::new(at.clone(), Reason::Zero));
    }
    check_rising(tier.durations.iter().copied(), &at, problems);
    check_range(
        i64::from(tier.sale_fee_percent),
        0,
        100,
        &location.field(names.sale_fee_percent),
        problems,
    );
    let fee = &tier.listing_fee;
    let at = location.field(names.listing_fee);
    check_range(i64::from(fee.rate), 0, i64::from(RATE_UNIT), &at, problems);
    if fee.step == 0 {
        problems.push(Problem::new(at.clone(), Reason::Zero));
    }
    if fee.min > fee.max {
        let reason = Reason::Inverted {
            min: i64::try_from(fee.min).unwrap_or(i64::MAX),
            max: i64::try_from(fee.max).unwrap_or(i64::MAX),
        };
        problems.push(Problem::new(at, reason));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn official() -> BazaarRules {
        let mut problems = Vec::new();
        let rules = BazaarRules::check(
            &BazaarRulesDoc::default(),
            &Location::file("bazaar.toml"),
            &mut problems,
        );
        assert!(problems.is_empty(), "{problems:?}");
        rules.unwrap()
    }

    /// Source: the reference's `NormalTax` (research 3 §B3), the fee the unmodified client computes: 500 up to a
    /// total of 100,000, 100,000 from 20,000,000, else `floor(total × 0.005)`.
    #[test]
    fn the_fee_without_a_medal_is_half_a_percent_from_500_to_100000() {
        let rules = official();
        let fee = |total| rules.listing_fee(false, total, 1);
        assert_eq!(fee(1), 500);
        assert_eq!(fee(100_000), 500);
        assert_eq!(fee(100_001), 500);
        assert_eq!(fee(100_200), 501);
        assert_eq!(fee(1_234_567), 6_172);
        assert_eq!(fee(19_999_999), 99_999);
        assert_eq!(fee(20_000_000), 100_000);
        assert_eq!(fee(100_000_000), 100_000);
        // The duration does not change it.
        assert_eq!(rules.listing_fee(false, 1_234_567, 30), 6_172);
    }

    /// Source: the reference's `MedalTax`: `floor((total − total % 2000) × days × 0.0005)` clamped to 50–10,000.
    #[test]
    fn the_fee_with_a_medal_is_per_day_on_the_total_rounded_down_to_2000() {
        let rules = official();
        let fee = |total, days| rules.listing_fee(true, total, days);
        assert_eq!(fee(1_999, 1), 50);
        assert_eq!(fee(1_000_000, 1), 500);
        assert_eq!(fee(1_001_999, 1), 500);
        assert_eq!(fee(1_002_000, 7), 3_507);
        assert_eq!(fee(1_000_000, 30), 10_000);
        assert_eq!(fee(1_000_000_000, 15), 10_000);
    }

    /// D167: 5 % of the sold total without a medal, none with one.
    #[test]
    fn the_sale_fee_is_a_percent_of_the_sold_total() {
        let rules = official();
        assert_eq!(rules.sale_fee(false, 999), 49);
        assert_eq!(rules.sale_fee(false, 100_000_000), 5_000_000);
        assert_eq!(rules.sale_fee(true, 100_000_000), 0);
    }

    #[test]
    fn durations_and_medals_are_looked_up() {
        let rules = official();
        assert_eq!(rules.duration_days(false, 1), Some(1));
        assert_eq!(rules.duration_days(false, 2), None);
        assert_eq!(rules.duration_days(true, 4), Some(30));
        assert_eq!(rules.duration_days(true, 0), None);
        let medal = rules.medal(ItemVnum::new(9067)).unwrap();
        assert_eq!((medal.days, medal.tier.code()), (7, 1));
        assert!(rules.medal(ItemVnum::new(1)).is_none());
        assert_eq!(rules.category(5).unwrap().sub.len(), 52);
    }

    #[test]
    fn tiers_are_checked() {
        let mut doc = BazaarRulesDoc::default();
        doc.without_medal.durations = vec![7, 1];
        doc.without_medal.max_unit_price = Some(200_000_000);
        doc.with_medal.listing_fee.min = 20_000;
        doc.medal.push(Medal {
            item: 5060,
            days: 1,
            tier: MedalTier::Gold,
        });
        let mut problems = Vec::new();
        assert!(BazaarRules::check(&doc, &Location::file("bazaar.toml"), &mut problems).is_none());
        let fields: Vec<_> = problems.iter().map(|p| p.location.field.unwrap()).collect();
        assert_eq!(
            fields,
            [
                "without_medal.max_unit_price",
                "without_medal.durations",
                "with_medal.listing_fee",
                "medal"
            ]
        );
    }
}

/// What an item's search keys read of the item itself beyond its definition ([`BazaarRules::search_keys`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ItemFacts {
    /// Its rarity.
    pub rarity: i8,
    /// Its upgrade (a shell's level).
    pub upgrade: u8,
    /// A specialist card's level.
    pub card_level: u8,
    /// A specialist card's perfection count.
    pub perfection: u8,
}

/// What `c_blist`'s filters read of a listed item: its category (0: none), up to two subcategories (0: none), its level
/// band (0: none; 1–10 by tens, 11 champion gear, 12–17 champion bands by tens), its rarity band (0: none; rarity + 1,
/// or a specialist card's perfection by tens) and its upgrade band (0: none; upgrade + 1).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct BazaarKeys {
    /// The category.
    pub category: u8,
    /// The subcategories.
    pub subs: [u8; 2],
    /// The level band.
    pub level: u8,
    /// The rarity band.
    pub rarity: u8,
    /// The upgrade band.
    pub upgrade: u8,
}

/// The level band of an item of `level`: by tens from 1 (1–10) to 10 (91–99), 0 outside; a heroic item's from 12
/// (1–10) to 17 (51–60), 11 (champion gear) outside.
#[must_use]
pub const fn level_band(level: u8, heroic: bool) -> u8 {
    if heroic {
        if level < 1 || level > 60 {
            11
        } else {
            level.div_ceil(10) + 11
        }
    } else if level < 1 || level > 99 {
        0
    } else {
        level.div_ceil(10)
    }
}

/// The category code and subcategory names of an item (the reference's categorisation; the names are the default
/// tree's).
fn category_of(stats: &ItemStats, attributes: &ItemAttributes) -> (u8, [Option<&'static str>; 2]) {
    let one = |name: Option<&'static str>| [name, None];
    match stats.kind {
        ItemKind::Weapon => (1, one(class_name(&stats.classes))),
        ItemKind::Armor => (2, one(class_name(&stats.classes))),
        ItemKind::Fashion => {
            let first = match stats.slot {
                Some(EquipSlot::Hat) => Some("hat"),
                Some(EquipSlot::Mask) => Some("accessory"),
                Some(EquipSlot::Gloves) => Some("gloves"),
                Some(EquipSlot::Boots) => Some("shoes"),
                Some(EquipSlot::CostumeSuit) => Some("costume"),
                Some(EquipSlot::CostumeHat) => Some("costume_hat"),
                Some(EquipSlot::WeaponSkin) => Some("costume_weapon"),
                Some(EquipSlot::Wings) => Some("costume_wings"),
                _ => None,
            };
            let second = match (stats.slot, stats.sex) {
                (Some(EquipSlot::CostumeSuit), Some(Sex::Male)) => Some("costume_male"),
                (Some(EquipSlot::CostumeSuit), Some(Sex::Female)) => Some("costume_female"),
                (Some(EquipSlot::CostumeHat), Some(Sex::Male)) => Some("costume_hat_male"),
                (Some(EquipSlot::CostumeHat), Some(Sex::Female)) => Some("costume_hat_female"),
                _ => None,
            };
            (3, [first, second])
        }
        ItemKind::Jewelry => (
            4,
            one(match stats.slot {
                Some(EquipSlot::Necklace) => Some("necklace"),
                Some(EquipSlot::Ring) => Some("ring"),
                Some(EquipSlot::Bracelet) => Some("bracelet"),
                Some(EquipSlot::Fairy) => Some("fairy"),
                Some(EquipSlot::Amulet) => Some("amulet"),
                _ => None,
            }),
        ),
        ItemKind::Specialist => (5, one(specialist_name(attributes.morph))),
        ItemKind::Shell => (
            8,
            one(Some(if stats.shell.is_some_and(|shell| shell.armor) {
                "clothing"
            } else {
                "weapon"
            })),
        ),
        ItemKind::Main => (9, one(Some("general_items"))),
        ItemKind::Upgrade => (9, one(Some("material"))),
        ItemKind::Production => (9, one(Some("production_item"))),
        ItemKind::Special => (9, one(Some("special_items"))),
        ItemKind::Potion => (9, one(Some("healing_potion"))),
        ItemKind::Event => (9, one(Some("event"))),
        ItemKind::Title => (9, one(Some("title"))),
        ItemKind::Sell => (10, one(Some("sale_item"))),
        ItemKind::Food => (10, one(Some("food"))),
        ItemKind::Snack => (10, one(Some("snack"))),
        ItemKind::Magical => (10, one(Some("magic_item"))),
        ItemKind::Material => (10, one(Some("ingredients"))),
        ItemKind::PetPartnerItem => (10, one(Some("partner_item"))),
        _ => (11, [None, None]),
    }
}

/// The weapon and armour subcategory of an item for one class only.
fn class_name(classes: &[Class]) -> Option<&'static str> {
    match classes {
        [Class::Swordsman] => Some("swordsman"),
        [Class::Archer] => Some("archer"),
        [Class::Mage] => Some("magician"),
        [Class::Adventurer] => Some("adventurer"),
        [Class::MartialArtist] => Some("martial_artist"),
        _ => None,
    }
}

/// A player's specialist card's subcategory by its morph.
///
/// Source: reference servers, the morph enum and the specialist subfilter mapping.
const fn specialist_name(morph: i32) -> Option<&'static str> {
    Some(match morph {
        1 => "pyjama",
        2 => "warrior",
        3 => "ninja",
        4 => "ranger",
        5 => "assassin",
        6 => "red_magician",
        7 => "holy_mage",
        8 => "chicken_costume",
        9 => "jajamaru",
        10 => "crusader",
        11 => "berserker",
        12 => "destroyer",
        13 => "wild_keeper",
        14 => "blue_magician",
        15 => "dark_gunner",
        16 => "pirate",
        17 => "gladiator",
        18 => "fire_cannoneer",
        19 => "volcano",
        20 => "battle_monk",
        21 => "scout",
        22 => "tide_lord",
        23 => "death_reaper",
        24 => "demon_hunter",
        25 => "seer",
        26 => "renegade",
        27 => "avenging_angel",
        28 => "archmage",
        29 => "draconic_fist",
        31 => "mystic_arts",
        32 => "wedding_costume",
        33 => "master_wolf",
        34 => "demon_warrior",
        35 => "angler",
        38 => "chef",
        39 => "waterfall_berserker",
        40 => "sunchaser",
        41 => "voodoo_priest",
        42 => "flame_druid",
        45 => "dragon_knight",
        46 => "blaster",
        47 => "gravity",
        48 => "hydraulic_fist",
        51 => "stone_breaker",
        52 => "fog_hunter",
        53 => "fire_storm",
        54 => "thunderer",
        55 => "achilles",
        56 => "admiral_yi",
        57 => "merlin",
        58 => "thor",
        _ => return None,
    })
}
