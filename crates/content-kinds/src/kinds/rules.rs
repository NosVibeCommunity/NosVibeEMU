//! The `upgrade rules` kind: the costs, rates and outcomes of the equipment upgrades (`upgrades/equipment.toml`;
//! decisions D146 and D150 of `docs/plan/phase-7.md`): the upgrade +1 to +10 (normal and heroic tables), rarity
//! gambling, the glove and boot sum, partner conversion and perfume, with the protection scrolls and amulets they
//! read. Server data the client does not hold: converted once from the reference data (D69's rule), then ours. Every
//! rate is in parts of 10,000 ([`RATE_UNIT`]); the rules that read the tables live in `systems/upgrades`.

use crate::kinds::cost::{
    Material, RATE_UNIT, check_materials, check_never_falling, check_range, check_rates, check_rising, is_false,
    materials_bytes,
};
use crate::kinds::names::Name;
use crate::problem::{Location, Problem, Reason};
use ids::{Class, ItemVnum};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The highest rarity gambling gives a normal item, and a heroic one (D146: not the reference's 8 on normal items).
pub const MAX_RARITY: [i8; 2] = [7, 8];

/// `upgrades/equipment.toml` as written.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct UpgradeRulesDoc {
    /// The protection scrolls and the reinforcement amulet of the upgrade.
    #[serde(default)]
    pub protection: Protection,
    /// The upgrade of normal items, one row per upgrade before the attempt.
    #[serde(default)]
    pub upgrade: Vec<UpgradeStep>,
    /// The upgrade of heroic items (D146: read, not the reference's table loaded and never read).
    #[serde(default)]
    pub upgrade_heroic: Vec<UpgradeStep>,
    /// Rarity gambling.
    #[serde(default)]
    pub rarity: Rarity,
    /// The glove and boot sum, one row per sum of the two upgrades.
    #[serde(default)]
    pub sum: Vec<SumStep>,
    /// Partner conversion.
    #[serde(default)]
    pub partner_conversion: PartnerConversion,
    /// Perfume.
    #[serde(default)]
    pub perfume: Perfume,
}

/// `[protection]`: the items that protect an upgrade or lower its cost.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Protection {
    /// The equipment protection scroll (`up_gr 20`; also rarity's `up_gr 21`): a failure keeps the item.
    #[serde(default)]
    pub scroll: u32,
    /// The gold protection scroll (`up_gr 43`): protects, and lowers the gold and the listed materials.
    #[serde(default)]
    pub gold_scroll: GoldScroll,
    /// The amulet that lets a fixed item be upgraded, one charge an attempt.
    #[serde(default)]
    pub reinforcement_amulet: u32,
    /// The release scroll: used on a fixed item, the item is no longer fixed (council P7B U11).
    #[serde(default)]
    pub release: u32,
}

/// `[protection.gold_scroll]`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GoldScroll {
    /// The scroll.
    #[serde(default)]
    pub item: u32,
    /// The percent of the gold and of the listed materials it leaves to pay (rounded down).
    #[serde(default)]
    pub percent: u8,
    /// The materials it lowers.
    #[serde(default)]
    pub materials: Vec<u32>,
}

/// `[[upgrade]]`, `[[upgrade_heroic]]`: an attempt on an item at `upgrade`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct UpgradeStep {
    /// The item's upgrade before the attempt.
    pub upgrade: u8,
    /// The rate of "fixed" (not on an item already fixed: its share goes to fail).
    #[serde(default)]
    pub fixed: u16,
    /// The rate of failure.
    #[serde(default)]
    pub fail: u16,
    /// The gold.
    pub gold: u32,
    /// The materials.
    #[serde(default)]
    pub materials: Vec<Material>,
}

/// `[rarity]`: rarity gambling (`up_gr 7`, `21`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Rarity {
    /// The gold of an attempt.
    #[serde(default)]
    pub gold: u32,
    /// The materials of an attempt.
    #[serde(default)]
    pub materials: Vec<Material>,
    /// The scroll of `up_gr 21`: a failure keeps the item; a new rarity applies only if higher.
    #[serde(default)]
    pub scroll: u32,
    /// The rate of success by the item's rarity before the attempt.
    #[serde(default)]
    pub success: Vec<RaritySuccess>,
    /// The weight of each new rarity (a normal item draws among those up to [`MAX_RARITY`]`[0]`).
    #[serde(default)]
    pub weights: Vec<RarityWeight>,
    /// The amulets.
    #[serde(default)]
    pub amulet: Vec<RarityAmulet>,
}

/// A row of `[rarity] success`: `{ rarity = 0, rate = 8000 }`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RaritySuccess {
    /// The rarity before the attempt.
    pub rarity: i8,
    /// The rate of success.
    pub rate: u16,
}

/// A row of `[rarity] weights`: `{ rarity = 1, weight = 2300 }`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RarityWeight {
    /// The new rarity.
    pub rarity: i8,
    /// Its weight.
    pub weight: u32,
}

/// What a rarity amulet does.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum AmuletEffect {
    /// A failure keeps the item; a charge is spent.
    #[default]
    Protection,
    /// Raises the rarity by one, without a draw; the amulet is spent.
    Increase,
}

/// `[[rarity.amulet]]`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RarityAmulet {
    /// The amulet.
    pub item: u32,
    /// What it does.
    pub effect: AmuletEffect,
    /// Only on heroic items (else only on normal ones).
    #[serde(default, skip_serializing_if = "is_false")]
    pub heroic: bool,
    /// The rate added to the success rate (the reference's "enhanced" amulets add 1,000).
    #[serde(default, skip_serializing_if = "is_zero")]
    pub bonus: u16,
    /// A success also gives the item a random shell (the reference's random and first increase champion amulets).
    #[serde(default, skip_serializing_if = "is_false")]
    pub shell: bool,
    /// The charges a new one has.
    #[serde(default = "one")]
    pub charges: u8,
}

const fn one() -> u8 {
    1
}

#[allow(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
const fn is_zero(value: &u16) -> bool {
    *value == 0
}

/// `[[sum]]`: summing two gloves or two boots whose upgrades sum to `upgrade`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct SumStep {
    /// The two items' upgrades summed.
    pub upgrade: u8,
    /// The gold.
    pub gold: u32,
    /// The materials.
    #[serde(default)]
    pub materials: Vec<Material>,
    /// The rate of success.
    pub success: u16,
}

/// `[partner_conversion]` (`up_gr 0`): an item becomes its partner version.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PartnerConversion {
    /// The gold: `gold_base + gold_per_level × the item's level`.
    #[serde(default)]
    pub gold_base: u32,
    /// See `gold_base`.
    #[serde(default)]
    pub gold_per_level: u32,
    /// The material spent, as many as the item's level.
    #[serde(default)]
    pub material: u32,
    /// The partner version of each kind of item.
    #[serde(default)]
    pub result: Vec<PartnerResult>,
}

/// The slot an item converts from.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ConvertSlot {
    /// A main weapon.
    #[default]
    Weapon,
    /// A secondary weapon (the reference turns a swordsman's into the ranged partner weapon, an archer's into the
    /// melee one).
    SecondaryWeapon,
    /// An armour.
    Armor,
}

/// `[[partner_conversion.result]]`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PartnerResult {
    /// The slot of the item converted.
    pub slot: ConvertSlot,
    /// The classes of the item converted.
    pub classes: Vec<Name<Class>>,
    /// A heroic item.
    #[serde(default, skip_serializing_if = "is_false")]
    pub heroic: bool,
    /// The partner item it becomes.
    pub item: u32,
}

/// `[perfume]`: binding an item bound to another character to the user (`guri 205`).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Perfume {
    /// The perfume item.
    #[serde(default)]
    pub item: u32,
    /// The bands by item level.
    #[serde(default)]
    pub band: Vec<PerfumeBand>,
}

/// `[[perfume.band]]`: items of levels `min_level` to `max_level`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PerfumeBand {
    /// The lowest level.
    pub min_level: u8,
    /// The highest level.
    pub max_level: u8,
    /// Heroic items (else normal ones).
    #[serde(default, skip_serializing_if = "is_false")]
    pub heroic: bool,
    /// The gold.
    pub gold: u32,
    /// The perfumes by the item's rarity; a rarity without a row cannot be perfumed.
    #[serde(default)]
    pub perfumes: Vec<PerfumeRow>,
}

/// A row of `perfumes`: `{ rarity = 4, amount = 5 }`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct PerfumeRow {
    /// The item's rarity.
    pub rarity: i8,
    /// The perfumes spent.
    pub amount: u16,
}

/// The equipment upgrade rules, checked ([`crate::reload::ContentPart::UpgradeRules`]). Empty when the content has no
/// `upgrades/equipment.toml`: [`UpgradeRules::is_present`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct UpgradeRules {
    present: bool,
    doc: UpgradeRulesDoc,
}

impl UpgradeRules {
    /// Whether the content has `upgrades/equipment.toml`.
    #[must_use]
    pub const fn is_present(&self) -> bool {
        self.present
    }

    /// The document, as checked (rows sorted).
    #[must_use]
    pub const fn doc(&self) -> &UpgradeRulesDoc {
        &self.doc
    }

    /// `[protection]`.
    #[must_use]
    pub const fn protection(&self) -> &Protection {
        &self.doc.protection
    }

    /// The upgrade row of an item at `upgrade` (heroic items read the heroic table); none above the table (D146:
    /// +11 to +13 have no source, owner question 1).
    #[must_use]
    pub fn upgrade(&self, heroic: bool, upgrade: u8) -> Option<&UpgradeStep> {
        let table = if heroic {
            &self.doc.upgrade_heroic
        } else {
            &self.doc.upgrade
        };
        table
            .binary_search_by_key(&upgrade, |row| row.upgrade)
            .ok()
            .and_then(|at| table.get(at))
    }

    /// `[rarity]`.
    #[must_use]
    pub const fn rarity(&self) -> &Rarity {
        &self.doc.rarity
    }

    /// The rate of success of gambling an item of `rarity` (0 without a row).
    #[must_use]
    pub fn rarity_success(&self, rarity: i8) -> u16 {
        self.doc
            .rarity
            .success
            .iter()
            .find(|row| row.rarity == rarity)
            .map_or(0, |row| row.rate)
    }

    /// The rarities a gamble may draw for a normal or heroic item, with their weights.
    pub fn rarity_weights(&self, heroic: bool) -> impl Iterator<Item = RarityWeight> + '_ {
        let most = MAX_RARITY[usize::from(heroic)];
        self.doc
            .rarity
            .weights
            .iter()
            .copied()
            .filter(move |row| row.rarity <= most)
    }

    /// The amulet row of an item, if it is a rarity amulet.
    #[must_use]
    pub fn amulet(&self, item: ItemVnum) -> Option<&RarityAmulet> {
        self.doc.rarity.amulet.iter().find(|row| row.item == item.get())
    }

    /// The sum row of two items whose upgrades sum to `upgrade`.
    #[must_use]
    pub fn sum(&self, upgrade: u8) -> Option<&SumStep> {
        self.doc.sum.iter().find(|row| row.upgrade == upgrade)
    }

    /// `[partner_conversion]`.
    #[must_use]
    pub const fn partner_conversion(&self) -> &PartnerConversion {
        &self.doc.partner_conversion
    }

    /// The partner item an item of `slot`, a class and heroic or not becomes.
    #[must_use]
    pub fn partner_item(&self, slot: ConvertSlot, class: Class, heroic: bool) -> Option<ItemVnum> {
        self.doc
            .partner_conversion
            .result
            .iter()
            .find(|row| row.slot == slot && row.heroic == heroic && row.classes.iter().any(|of| of.0 == class))
            .map(|row| ItemVnum::new(row.item))
    }

    /// `[perfume]`.
    #[must_use]
    pub const fn perfume(&self) -> &Perfume {
        &self.doc.perfume
    }

    /// The perfume band of an item of `level`, heroic or not.
    #[must_use]
    pub fn perfume_band(&self, level: u8, heroic: bool) -> Option<&PerfumeBand> {
        self.doc
            .perfume
            .band
            .iter()
            .find(|band| band.heroic == heroic && (band.min_level..=band.max_level).contains(&level))
    }

    /// Every item the tables name, with the field naming it (for the whole-content check).
    pub fn items(&self) -> impl Iterator<Item = (&'static str, u32)> + '_ {
        let doc = &self.doc;
        let mut out: Vec<(&'static str, u32)> = Vec::new();
        let mut push = |field: &'static str, item: u32| {
            if item != 0 {
                out.push((field, item));
            }
        };
        push("protection.scroll", doc.protection.scroll);
        push("protection.gold_scroll.item", doc.protection.gold_scroll.item);
        push("protection.reinforcement_amulet", doc.protection.reinforcement_amulet);
        push("protection.release", doc.protection.release);
        for &item in &doc.protection.gold_scroll.materials {
            push("protection.gold_scroll.materials", item);
        }
        for row in &doc.upgrade {
            row.materials.iter().for_each(|m| push("upgrade.materials", m.item));
        }
        for row in &doc.upgrade_heroic {
            row.materials
                .iter()
                .for_each(|m| push("upgrade_heroic.materials", m.item));
        }
        doc.rarity
            .materials
            .iter()
            .for_each(|m| push("rarity.materials", m.item));
        push("rarity.scroll", doc.rarity.scroll);
        doc.rarity
            .amulet
            .iter()
            .for_each(|row| push("rarity.amulet.item", row.item));
        for row in &doc.sum {
            row.materials.iter().for_each(|m| push("sum.materials", m.item));
        }
        push("partner_conversion.material", doc.partner_conversion.material);
        doc.partner_conversion
            .result
            .iter()
            .for_each(|row| push("partner_conversion.result.item", row.item));
        push("perfume.item", doc.perfume.item);
        out.into_iter()
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        let doc = &self.doc;
        let steps = |rows: &[UpgradeStep]| {
            size_of_val(rows) + rows.iter().map(|row| materials_bytes(&row.materials)).sum::<usize>()
        };
        steps(&doc.upgrade)
            + steps(&doc.upgrade_heroic)
            + size_of_val(&*doc.protection.gold_scroll.materials)
            + materials_bytes(&doc.rarity.materials)
            + size_of_val(&*doc.rarity.success)
            + size_of_val(&*doc.rarity.weights)
            + size_of_val(&*doc.rarity.amulet)
            + size_of_val(&*doc.sum)
            + doc.sum.iter().map(|row| materials_bytes(&row.materials)).sum::<usize>()
            + size_of_val(&*doc.partner_conversion.result)
            + doc
                .partner_conversion
                .result
                .iter()
                .map(|row| size_of_val(&*row.classes))
                .sum::<usize>()
            + size_of_val(&*doc.perfume.band)
            + doc
                .perfume
                .band
                .iter()
                .map(|band| size_of_val(&*band.perfumes))
                .sum::<usize>()
    }

    /// The document checked: the upgrade tables by rising upgrade, `fixed + fail` at most [`RATE_UNIT`], the gold never
    /// falling; materials with amounts above 0; the gold scroll's percent 1 to 100 when it has an item; the rarity
    /// rates at most [`RATE_UNIT`], each rarity once, the weights' rarities 1 to [`MAX_RARITY`]`[1]` and not all 0;
    /// each amulet once with a charge at least; the sum table by rising upgrade with rates at most [`RATE_UNIT`];
    /// partner results with a class; perfume bands with `min_level` at most `max_level`, never overlapping for one
    /// kind, each rarity once.
    pub fn check(doc: &UpgradeRulesDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let mut doc = doc.clone();
        for (field, table) in [
            ("upgrade", &mut doc.upgrade),
            ("upgrade_heroic", &mut doc.upgrade_heroic),
        ] {
            let at = location.field(field);
            check_rising(table.iter().map(|row| row.upgrade), &at, problems);
            check_never_falling(table.iter().map(|row| row.gold), &at, problems);
            for row in table.iter() {
                check_rates(&[row.fixed, row.fail], &at, problems);
                check_materials(&row.materials, &at, problems);
            }
        }
        let gold_scroll = &doc.protection.gold_scroll;
        if gold_scroll.item != 0 {
            check_range(
                i64::from(gold_scroll.percent),
                1,
                100,
                &location.field("protection.gold_scroll.percent"),
                problems,
            );
        }
        rarity(&mut doc.rarity, location, problems);
        let at = location.field("sum");
        check_rising(doc.sum.iter().map(|row| row.upgrade), &at, problems);
        for row in &doc.sum {
            check_rates(&[row.success], &at, problems);
            check_materials(&row.materials, &at, problems);
        }
        for row in &doc.partner_conversion.result {
            if row.classes.is_empty() {
                problems.push(Problem::new(
                    location.field("partner_conversion.result.classes"),
                    Reason::Missing,
                ));
            }
        }
        perfume(&mut doc.perfume, location, problems);
        (problems.len() == before).then_some(Self { present: true, doc })
    }
}

fn rarity(rarity: &mut Rarity, location: &Location, problems: &mut Vec<Problem>) {
    let at = location.field("rarity.success");
    rarity.success.sort_by_key(|row| row.rarity);
    check_rising(rarity.success.iter().map(|row| row.rarity), &at, problems);
    for row in &rarity.success {
        check_rates(&[row.rate], &at, problems);
    }
    let at = location.field("rarity.weights");
    rarity.weights.sort_by_key(|row| row.rarity);
    check_rising(rarity.weights.iter().map(|row| row.rarity), &at, problems);
    for row in &rarity.weights {
        check_range(i64::from(row.rarity), 1, i64::from(MAX_RARITY[1]), &at, problems);
    }
    if !rarity.weights.is_empty() && rarity.weights.iter().all(|row| row.weight == 0) {
        problems.push(Problem::new(at, Reason::NoDraw));
    }
    check_materials(&rarity.materials, &location.field("rarity.materials"), problems);
    let mut seen = BTreeSet::new();
    for amulet in &rarity.amulet {
        if !seen.insert(amulet.item) {
            problems.push(Problem::new(
                location.field("rarity.amulet.item"),
                Reason::DuplicateName(format!("item {}", amulet.item)),
            ));
        }
        if amulet.bonus > RATE_UNIT {
            problems.push(Problem::new(
                location.field("rarity.amulet.bonus"),
                Reason::Rates {
                    sum: u32::from(amulet.bonus),
                },
            ));
        }
        if amulet.charges == 0 {
            problems.push(Problem::new(location.field("rarity.amulet.charges"), Reason::Zero));
        }
    }
}

fn perfume(perfume: &mut Perfume, location: &Location, problems: &mut Vec<Problem>) {
    let at = location.field("perfume.band");
    perfume.band.sort_by_key(|band| (band.heroic, band.min_level));
    for band in &mut perfume.band {
        if band.min_level > band.max_level {
            problems.push(Problem::new(
                at.clone(),
                Reason::Inverted {
                    min: i64::from(band.min_level),
                    max: i64::from(band.max_level),
                },
            ));
        }
        band.perfumes.sort_by_key(|row| row.rarity);
        check_rising(band.perfumes.iter().map(|row| row.rarity), &at, problems);
        for row in &band.perfumes {
            if row.amount == 0 {
                problems.push(Problem::new(at.clone(), Reason::Zero));
            }
        }
    }
    for pair in perfume.band.windows(2) {
        if let [a, b] = pair
            && a.heroic == b.heroic
            && b.min_level <= a.max_level
        {
            problems.push(Problem::new(
                at.clone(),
                Reason::OutOfRange {
                    value: i64::from(b.min_level),
                    least: i64::from(a.max_level) + 1,
                    most: i64::from(u8::MAX),
                },
            ));
        }
    }
}
