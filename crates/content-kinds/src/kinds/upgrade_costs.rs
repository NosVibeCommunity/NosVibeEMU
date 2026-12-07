//! The cost and rate tables format 5 adds to the upgrade files (decisions D147–D149 and D150 of
//! `docs/plan/phase-7.md`): the shell identification, application and upgrade (`upgrades/shells.toml`), rune carving
//! (`upgrades/runes.toml`), cellon costs and chances (`upgrades/cellons.toml`) and tattoo learning, upgrading and
//! changing (`upgrades/tattoos.toml`). Each file's new tables are checked with the file; the items they name are
//! checked with the whole candidate. Every rate is in parts of 10,000.

use crate::kinds::cost::{
    Material, check_materials, check_never_falling, check_range, check_rates, check_rising, is_false, materials_bytes,
};
use crate::problem::{Location, Problem, Reason};
use serde::{Deserialize, Serialize};

/// The shells' new tables, as written in `upgrades/shells.toml` and kept as checked.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ShellRules {
    /// `[identify]`: identifying a shell with rainbow pearls (`guri 204`).
    #[serde(default)]
    pub identify: ShellIdentify,
    /// `[apply]`: putting a shell on an item, and erasing it.
    #[serde(default)]
    pub apply: ShellApply,
    /// `[[upgrade]]`: the shell upgrade, one row per total weight of the item's lines before the attempt (second
    /// reference server's configuration).
    #[serde(default)]
    pub upgrade: Vec<ShellUpgradeStep>,
    /// `[upgrade_modes]`: what each scroll of the shell upgrade changes.
    #[serde(default)]
    pub upgrade_modes: ShellUpgradeModes,
    /// `[upgrade_items]`: the solvent and the purifier.
    #[serde(default)]
    pub upgrade_items: ShellUpgradeItems,
}

/// `[identify]`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ShellIdentify {
    /// The rainbow pearl.
    #[serde(default)]
    pub pearl: u32,
    /// The pearls an identification spends: `level / levels_per_pearl + rarity` (reference); 0 when absent refuses
    /// every identification.
    #[serde(default)]
    pub levels_per_pearl: u8,
}

/// `[apply]`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ShellApply {
    /// The rate at which an item that already has lines loses the shell instead (reference: one time in two).
    #[serde(default)]
    pub loss: u16,
    /// The magic eraser: removes every shell line.
    #[serde(default)]
    pub eraser: u32,
}

/// `[[upgrade]]` of `shells.toml`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ShellUpgradeStep {
    /// The total weight of the item's lines before the attempt.
    pub weight: u8,
    /// The rate of failure (nothing changes).
    #[serde(default)]
    pub fail: u16,
    /// The rate of the downgrade (the last raised line loses a weight, unless protected).
    #[serde(default)]
    pub downgrade: u16,
    /// The gold.
    pub gold: u32,
    /// The materials.
    #[serde(default)]
    pub materials: Vec<Material>,
}

/// `[upgrade_modes]`: the premium, powerful and divine modes (`up_gr 104 … 150|151|152`; the normal mode is the
/// table alone).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ShellUpgradeModes {
    /// Premium.
    #[serde(default)]
    pub premium: ShellUpgradeMode,
    /// Powerful.
    #[serde(default)]
    pub powerful: ShellUpgradeMode,
    /// Divine.
    #[serde(default)]
    pub divine: ShellUpgradeMode,
}

/// A mode of the shell upgrade.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ShellUpgradeMode {
    /// The scroll it spends.
    #[serde(default)]
    pub scroll: u32,
    /// Protects from the downgrade.
    #[serde(default, skip_serializing_if = "is_false")]
    pub protects: bool,
    /// Always succeeds.
    #[serde(default, skip_serializing_if = "is_false")]
    pub always_succeeds: bool,
    /// The part of the success rate added, taken from the failure rate (second reference: success × bonus / 10,000,
    /// at most the failure rate).
    #[serde(default)]
    pub success_bonus: u16,
    /// The part of the gold taken off.
    #[serde(default)]
    pub gold_reduction: u16,
    /// The rate at which a failure keeps the materials.
    #[serde(default)]
    pub keep_materials: u16,
}

/// `[upgrade_items]`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ShellUpgradeItems {
    /// The solvent: the last raised line down one, once until the next upgrade.
    #[serde(default)]
    pub solvent: u32,
    /// The purifier: every weight back to 0.
    #[serde(default)]
    pub purifier: u32,
}

impl ShellRules {
    /// The upgrade row at a total weight.
    #[must_use]
    pub fn upgrade_step(&self, weight: u8) -> Option<&ShellUpgradeStep> {
        self.upgrade
            .binary_search_by_key(&weight, |row| row.weight)
            .ok()
            .and_then(|at| self.upgrade.get(at))
    }

    /// Every item the tables name, with its field.
    pub(crate) fn items(&self, out: &mut Vec<(&'static str, u32)>) {
        let mut push = |field, item| {
            if item != 0 {
                out.push((field, item));
            }
        };
        push("identify.pearl", self.identify.pearl);
        push("apply.eraser", self.apply.eraser);
        for row in &self.upgrade {
            row.materials.iter().for_each(|m| push("upgrade.materials", m.item));
        }
        push("upgrade_modes.premium.scroll", self.upgrade_modes.premium.scroll);
        push("upgrade_modes.powerful.scroll", self.upgrade_modes.powerful.scroll);
        push("upgrade_modes.divine.scroll", self.upgrade_modes.divine.scroll);
        push("upgrade_items.solvent", self.upgrade_items.solvent);
        push("upgrade_items.purifier", self.upgrade_items.purifier);
    }

    pub(crate) fn heap_bytes(&self) -> usize {
        size_of_val(&*self.upgrade)
            + self
                .upgrade
                .iter()
                .map(|row| materials_bytes(&row.materials))
                .sum::<usize>()
    }

    /// Checked: the loss rate at most 10,000; the upgrade rows by rising weight, `fail + downgrade` at most 10,000;
    /// each mode's rates at most 10,000. Sorts the rows.
    pub(crate) fn check(&mut self, location: &Location, problems: &mut Vec<Problem>) {
        check_rates(&[self.apply.loss], &location.field("apply.loss"), problems);
        self.upgrade.sort_by_key(|row| row.weight);
        let at = location.field("upgrade");
        check_rising(self.upgrade.iter().map(|row| row.weight), &at, problems);
        for row in &self.upgrade {
            check_rates(&[row.fail, row.downgrade], &at, problems);
            check_materials(&row.materials, &at, problems);
        }
        let modes = &self.upgrade_modes;
        for mode in [modes.premium, modes.powerful, modes.divine] {
            let at = location.field("upgrade_modes");
            for rate in [mode.success_bonus, mode.gold_reduction, mode.keep_materials] {
                check_rates(&[rate], &at, problems);
            }
        }
    }
}

/// The runes' new tables, as written in `upgrades/runes.toml` and kept as checked.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RuneCarving {
    /// `[carving]`: which items may be carved, per side.
    #[serde(default)]
    pub carving: CarvingSides,
    /// `[[step]]`: an attempt on an item carved to `level`, per side.
    #[serde(default)]
    pub step: Vec<RuneStep>,
    /// `[scrolls]`: the scrolls and tools of carving.
    #[serde(default)]
    pub scrolls: RuneScrolls,
}

/// `[carving]`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CarvingSides {
    /// Weapons.
    #[serde(default)]
    pub weapon: CarvingSide,
    /// Armours.
    #[serde(default)]
    pub armor: CarvingSide,
}

/// What a side's items need to be carved, and what its premium scrolls add.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CarvingSide {
    /// The item's lowest level.
    #[serde(default)]
    pub min_level: u8,
    /// Only heroic items.
    #[serde(default, skip_serializing_if = "is_false")]
    pub heroic: bool,
    /// The rate the premium scroll (`up_gr 84`) adds to success.
    #[serde(default)]
    pub premium_bonus: u16,
    /// The rate the super premium scroll (`up_gr 91`) adds to success.
    #[serde(default)]
    pub super_premium_bonus: u16,
}

/// `[[step]]` of `runes.toml`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RuneStep {
    /// An armour's step (else a weapon's).
    #[serde(default, skip_serializing_if = "is_false")]
    pub armor: bool,
    /// The item's carved level before the attempt.
    pub level: u8,
    /// The rate of failure.
    #[serde(default)]
    pub fail: u16,
    /// The rate of ruin (unless protected).
    #[serde(default)]
    pub ruin: u16,
    /// The gold.
    pub gold: u32,
    /// The materials.
    #[serde(default)]
    pub materials: Vec<Material>,
}

/// `[scrolls]` of `runes.toml`. Each list is tried in order: the first held is spent (the limited copies first).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RuneScrolls {
    /// The fortune scrolls (`up_gr 86`): protect, and add `fortune_bonus`.
    #[serde(default)]
    pub fortune: Vec<u32>,
    /// What a fortune scroll adds to success.
    #[serde(default)]
    pub fortune_bonus: u16,
    /// The premium scrolls (`up_gr 84`).
    #[serde(default)]
    pub premium: Vec<u32>,
    /// The percent of the gold a premium attempt pays.
    #[serde(default)]
    pub premium_gold_percent: u8,
    /// The super premium scrolls (`up_gr 91`).
    #[serde(default)]
    pub super_premium: Vec<u32>,
    /// The rate at which a protected failure still spends the materials (reference: one time in two).
    #[serde(default)]
    pub protected_materials: u16,
    /// The anvil: repairs a ruined item.
    #[serde(default)]
    pub anvil: u32,
    /// The hammer: back to +0 without lines.
    #[serde(default)]
    pub hammer: u32,
    /// The solvent: one level and the newest line off, once.
    #[serde(default)]
    pub solvent: u32,
}

impl RuneCarving {
    /// The step of a side at a carved level.
    #[must_use]
    pub fn step(&self, armor: bool, level: u8) -> Option<&RuneStep> {
        self.step.iter().find(|row| row.armor == armor && row.level == level)
    }

    /// The side's rules.
    #[must_use]
    pub const fn side(&self, armor: bool) -> CarvingSide {
        if armor { self.carving.armor } else { self.carving.weapon }
    }

    pub(crate) fn items(&self, out: &mut Vec<(&'static str, u32)>) {
        let mut push = |field, item| {
            if item != 0 {
                out.push((field, item));
            }
        };
        for row in &self.step {
            row.materials.iter().for_each(|m| push("step.materials", m.item));
        }
        let scrolls = &self.scrolls;
        scrolls.fortune.iter().for_each(|&item| push("scrolls.fortune", item));
        scrolls.premium.iter().for_each(|&item| push("scrolls.premium", item));
        scrolls
            .super_premium
            .iter()
            .for_each(|&item| push("scrolls.super_premium", item));
        push("scrolls.anvil", scrolls.anvil);
        push("scrolls.hammer", scrolls.hammer);
        push("scrolls.solvent", scrolls.solvent);
    }

    pub(crate) fn heap_bytes(&self) -> usize {
        let scrolls = &self.scrolls;
        size_of_val(&*self.step)
            + self
                .step
                .iter()
                .map(|row| materials_bytes(&row.materials))
                .sum::<usize>()
            + size_of_val(&*scrolls.fortune)
            + size_of_val(&*scrolls.premium)
            + size_of_val(&*scrolls.super_premium)
    }

    /// Checked: each side's steps by rising level, `fail + ruin` at most 10,000; the bonuses at most 10,000; the
    /// premium percent 0 to 100. Sorts the steps by side and level. The gold is not checked for order: the reference
    /// data's falls at five levels (99,000 at +2, 55,000 at +3; `docs/spec/content/format.md`, open question).
    pub(crate) fn check(&mut self, location: &Location, problems: &mut Vec<Problem>) {
        self.step.sort_by_key(|row| (row.armor, row.level));
        let at = location.field("step");
        for armor in [false, true] {
            let side = || self.step.iter().filter(move |row| row.armor == armor);
            check_rising(side().map(|row| row.level), &at, problems);
            for row in side() {
                check_rates(&[row.fail, row.ruin], &at, problems);
                check_materials(&row.materials, &at, problems);
            }
        }
        let at = location.field("carving");
        for side in [self.carving.weapon, self.carving.armor] {
            check_rates(&[side.premium_bonus], &at, problems);
            check_rates(&[side.super_premium_bonus], &at, problems);
        }
        let scrolls = &self.scrolls;
        let at = location.field("scrolls");
        check_rates(&[scrolls.fortune_bonus], &at, problems);
        check_rates(&[scrolls.protected_materials], &at, problems);
        check_range(i64::from(scrolls.premium_gold_percent), 0, 100, &at, problems);
    }
}

/// The cellons' new tables, as written in `upgrades/cellons.toml` and kept as checked.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CellonCosts {
    /// `[[cost]]`: the cellon item and the gold of each cellon level.
    #[serde(default)]
    pub cost: Vec<CellonCost>,
    /// The rate of success by the number of lines the jewel holds (index 0: none).
    #[serde(default)]
    pub chances: Vec<u16>,
    /// The cellon eraser: clears every line.
    #[serde(default)]
    pub eraser: u32,
}

/// `[[cost]]` of `cellons.toml`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CellonCost {
    /// The cellon level.
    pub level: u8,
    /// The cellon item of this level.
    pub item: u32,
    /// The gold of an attempt with it.
    pub gold: u32,
}

impl CellonCosts {
    /// The cost row of a cellon item.
    #[must_use]
    pub fn of_item(&self, item: ids::ItemVnum) -> Option<&CellonCost> {
        self.cost.iter().find(|row| row.item == item.get())
    }

    /// The rate of success for a jewel holding `lines` lines (none past the table).
    #[must_use]
    pub fn chance(&self, lines: usize) -> Option<u16> {
        self.chances.get(lines).copied()
    }

    pub(crate) fn items(&self, out: &mut Vec<(&'static str, u32)>) {
        for row in &self.cost {
            out.push(("cost.item", row.item));
        }
        if self.eraser != 0 {
            out.push(("eraser", self.eraser));
        }
    }

    pub(crate) fn heap_bytes(&self) -> usize {
        size_of_val(&*self.cost) + size_of_val(&*self.chances)
    }

    /// Checked: levels from 1 rising, the gold never falling, each item once; each chance at most 10,000. Sorts the
    /// rows.
    pub(crate) fn check(&mut self, location: &Location, problems: &mut Vec<Problem>) {
        self.cost.sort_by_key(|row| row.level);
        let at = location.field("cost");
        check_rising(self.cost.iter().map(|row| row.level), &at, problems);
        check_never_falling(self.cost.iter().map(|row| row.gold), &at, problems);
        if self.cost.first().is_some_and(|row| row.level == 0) {
            problems.push(Problem::new(at.clone(), Reason::Zero));
        }
        let mut items: Vec<u32> = self.cost.iter().map(|row| row.item).collect();
        items.sort_unstable();
        if items.windows(2).any(|pair| pair[0] == pair[1]) {
            problems.push(Problem::new(at, Reason::DuplicateName("cellon item".into())));
        }
        for &chance in &self.chances {
            check_rates(&[chance], &location.field("chances"), problems);
        }
    }
}

/// The tattoos' new tables, as written in `upgrades/tattoos.toml` and kept as checked.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TattooCosts {
    /// `[learn]`: learning a design from its book.
    #[serde(default)]
    pub learn: TattooLearn,
    /// `[[step]]`: upgrading a tattoo at `upgrade`.
    #[serde(default)]
    pub step: Vec<TattooStep>,
    /// `[change]`: changing a tattoo's pattern, and the protection and remover items.
    #[serde(default)]
    pub change: TattooChange,
}

/// `[learn]`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TattooLearn {
    /// The most tattoos a character has.
    #[serde(default)]
    pub most: u8,
    /// The gold.
    #[serde(default)]
    pub gold: u32,
    /// The materials.
    #[serde(default)]
    pub materials: Vec<Material>,
}

/// `[[step]]` of `tattoos.toml`.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TattooStep {
    /// The tattoo's upgrade before the attempt.
    pub upgrade: u8,
    /// The rate of failure.
    #[serde(default)]
    pub fail: u16,
    /// The rate of the downgrade by one (unless protected or at 0).
    #[serde(default)]
    pub downgrade: u16,
    /// The gold.
    pub gold: u32,
    /// The materials.
    #[serde(default)]
    pub materials: Vec<Material>,
}

/// `[change]`. Each list is tried in order: the first held is spent (the limited copies first).
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TattooChange {
    /// The scrolls that change the pattern to a chosen one.
    #[serde(default)]
    pub scrolls: Vec<u32>,
    /// The scrolls that change it to a random one.
    #[serde(default)]
    pub random_scrolls: Vec<u32>,
    /// The protection scroll of `up_gr 85`.
    #[serde(default)]
    pub protection: u32,
    /// The remover (`up_gr 82 2 …`).
    #[serde(default)]
    pub remover: u32,
    /// The crystals that change the pattern to a design of another cast (`tchange 0`).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub crystals: Vec<u32>,
}

impl TattooCosts {
    /// The step at an upgrade.
    #[must_use]
    pub fn step(&self, upgrade: u8) -> Option<&TattooStep> {
        self.step
            .binary_search_by_key(&upgrade, |row| row.upgrade)
            .ok()
            .and_then(|at| self.step.get(at))
    }

    pub(crate) fn items(&self, out: &mut Vec<(&'static str, u32)>) {
        let mut push = |field, item| {
            if item != 0 {
                out.push((field, item));
            }
        };
        self.learn
            .materials
            .iter()
            .for_each(|m| push("learn.materials", m.item));
        for row in &self.step {
            row.materials.iter().for_each(|m| push("step.materials", m.item));
        }
        self.change
            .scrolls
            .iter()
            .for_each(|&item| push("change.scrolls", item));
        self.change
            .random_scrolls
            .iter()
            .for_each(|&item| push("change.random_scrolls", item));
        push("change.protection", self.change.protection);
        push("change.remover", self.change.remover);
        self.change
            .crystals
            .iter()
            .for_each(|&item| push("change.crystals", item));
    }

    pub(crate) fn heap_bytes(&self) -> usize {
        materials_bytes(&self.learn.materials)
            + size_of_val(&*self.step)
            + self
                .step
                .iter()
                .map(|row| materials_bytes(&row.materials))
                .sum::<usize>()
            + size_of_val(&*self.change.scrolls)
            + size_of_val(&*self.change.random_scrolls)
    }

    /// Checked: the learning materials; the steps by rising upgrade, `fail + downgrade` at most 10,000, the gold never
    /// falling. Sorts the steps.
    pub(crate) fn check(&mut self, location: &Location, problems: &mut Vec<Problem>) {
        check_materials(&self.learn.materials, &location.field("learn.materials"), problems);
        self.step.sort_by_key(|row| row.upgrade);
        let at = location.field("step");
        check_rising(self.step.iter().map(|row| row.upgrade), &at, problems);
        check_never_falling(self.step.iter().map(|row| row.gold), &at, problems);
        for row in &self.step {
            check_rates(&[row.fail, row.downgrade], &at, problems);
            check_materials(&row.materials, &at, problems);
        }
    }
}
