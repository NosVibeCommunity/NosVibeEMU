//! The upgrade kinds: shell options and their draw tables (`upgrades/shells.toml`), carved runes
//! (`upgrades/runes.toml`), cellon options (`upgrades/cellons.toml`) and tattoo designs (`upgrades/tattoos.toml`)
//! (`docs/spec/content/format.md` §2).
//!
//! Server-side data the client does not hold: converted once from the reference servers' configuration files the owner
//! provides, then ours and edited by hand (decision D69). Each file is one document, checked alone here and against
//! the items, skills, cards and texts with the whole candidate.

use crate::kinds::effect::{ScaleName, Slot, decode_text, slot};
use crate::kinds::item::ShellKind;
use crate::kinds::upgrade_costs::{
    CarvingSides, CellonCost, CellonCosts, RuneCarving, RuneScrolls, RuneStep, ShellApply, ShellIdentify, ShellRules,
    ShellUpgradeItems, ShellUpgradeModes, ShellUpgradeStep, TattooChange, TattooCosts, TattooLearn, TattooStep,
};
use crate::problem::{Location, Problem, Reason};
use effects::{BCardId, CellonOption, Container, Coverage, DecodeError, ShellOption};
use ids::{CellonOptionId, ItemVnum, RuneId, ShellOptionId, SkillVnum};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The letter grade of a shell option's range and of a draw category: C, B, A, S, and PvP. Source: reference server,
/// shell option ranges (`c_range_values` ...) and its shell commands' grades.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[serde(rename_all = "snake_case")]
pub enum ShellGrade {
    /// C.
    C,
    /// B.
    B,
    /// A.
    A,
    /// S.
    S,
    /// PvP.
    Pvp,
}

impl ShellGrade {
    /// Every grade.
    pub const ALL: [Self; 5] = [Self::C, Self::B, Self::A, Self::S, Self::Pvp];
}

/// The first armour shell option code: 1–50 are weapon options, 51–96 armour options (`effects::ShellOption`).
pub const FIRST_ARMOR_SHELL_OPTION: u8 = 51;

/// `upgrades/shells.toml` as written.
#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ShellsDoc {
    /// The options.
    #[serde(default)]
    pub option: Vec<ShellOptionDoc>,
    /// The categories lines are drawn from.
    #[serde(default)]
    pub category: Vec<ShellCategoryDoc>,
    /// The draw tables: per shell kind, weapon or armour, and rarity, the category of each line.
    #[serde(default)]
    pub draw: Vec<ShellDrawDoc>,
    /// `[identify]` (format 5).
    #[serde(default)]
    pub identify: ShellIdentify,
    /// `[apply]` (format 5).
    #[serde(default)]
    pub apply: ShellApply,
    /// `[[upgrade]]`: the shell upgrade by total weight (format 5).
    #[serde(default)]
    pub upgrade: Vec<ShellUpgradeStep>,
    /// `[upgrade_modes]` (format 5).
    #[serde(default)]
    pub upgrade_modes: ShellUpgradeModes,
    /// `[upgrade_items]` (format 5).
    #[serde(default)]
    pub upgrade_items: ShellUpgradeItems,
}

/// A shell option.
#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ShellOptionDoc {
    /// The client's option code (`ShellOptionId`): 1–50 weapon options, 51–96 armour options (its name in commands is
    /// the code's, `effects::ShellOption::name`).
    pub id: u8,
    /// Its text: a key of `texts/<lang>/client.txt`.
    pub text: u32,
    /// The range of its value per grade, `[least, most]`, at the shell level the ranges are written for
    /// (`docs/spec/content/format.md`, open question: the level scaling); a grade without a range does not have it.
    #[serde(default)]
    pub ranges: GradeRanges,
    /// What one weight of the shell upgrade adds to a line of the option: the sheet reads `value + weight × bonus`
    /// (second reference server's `upgrade_bonus`; format 5).
    #[serde(default, skip_serializing_if = "is_zero_i32")]
    pub upgrade_bonus: i32,
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if takes a reference"
)]
const fn is_zero_i32(value: &i32) -> bool {
    *value == 0
}

/// The ranges of an option per grade: `ranges = { c = [80, 100], b = [120, 150] }`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct GradeRanges {
    /// C.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub c: Option<[i32; 2]>,
    /// B.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub b: Option<[i32; 2]>,
    /// A.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub a: Option<[i32; 2]>,
    /// S.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub s: Option<[i32; 2]>,
    /// PvP.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub pvp: Option<[i32; 2]>,
}

impl GradeRanges {
    /// Each grade with its range, in grade order.
    fn each(&self) -> impl Iterator<Item = (ShellGrade, [i32; 2])> {
        ShellGrade::ALL
            .into_iter()
            .zip([self.c, self.b, self.a, self.s, self.pvp])
            .filter_map(|(grade, range)| Some((grade, range?)))
    }
}

/// A category of shell options.
#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ShellCategoryDoc {
    /// Its name, unique.
    pub name: String,
    /// The grade its options are drawn at.
    pub grade: Option<ShellGrade>,
    /// Its options.
    pub options: Vec<u8>,
    /// The weight of each option; all 1 when absent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub weights: Vec<u32>,
}

/// A draw table.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ShellDrawDoc {
    /// The shell kind.
    pub shell: ShellKind,
    /// An armour shell.
    #[serde(default)]
    pub armor: bool,
    /// The item's rarity.
    pub rarity: i8,
    /// The category of each line, in order.
    pub lines: Vec<String>,
    /// The chance of each line in percent, in order; all 100 when absent (a line below 100 may be left out).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chances: Vec<u8>,
}

/// A shell option, checked.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ShellOptionDef {
    /// Its code.
    pub id: ShellOptionId,
    /// The option its code is: its name in commands, and what a line of it decodes to (`effects::decode::shell`).
    pub option: ShellOption,
    /// Its text key (the client's constant strings).
    pub text: u32,
    /// An armour option (codes 51–96).
    pub armor: bool,
    /// Its range per grade, in grade order.
    pub ranges: Box<[(ShellGrade, [i32; 2])]>,
    /// What one weight of the shell upgrade adds to a line of it.
    pub upgrade_bonus: i32,
}

impl ShellOptionDef {
    /// Its range at a grade, if it has one.
    #[must_use]
    pub fn range(&self, grade: ShellGrade) -> Option<[i32; 2]> {
        self.ranges.iter().find(|(at, _)| *at == grade).map(|&(_, range)| range)
    }
}

/// A category, checked.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ShellCategory {
    /// Its name.
    pub name: Box<str>,
    /// Its grade.
    pub grade: ShellGrade,
    /// Its options with their weights.
    pub options: Box<[(ShellOptionId, u32)]>,
}

/// A draw table, checked.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ShellDraw {
    /// The shell kind.
    pub shell: ShellKind,
    /// An armour shell.
    pub armor: bool,
    /// The rarity.
    pub rarity: i8,
    /// The category of each line, as positions in [`Shells::categories`].
    pub lines: Box<[u16]>,
    /// The chance of each line in percent (100: always drawn).
    pub chances: Box<[u8]>,
}

/// The shell options, categories and draw tables of a version ([`crate::reload::ContentPart::Shells`]).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Shells {
    options: Box<[ShellOptionDef]>,
    categories: Box<[ShellCategory]>,
    draws: Box<[ShellDraw]>,
    /// The index "shell options by grade and item kind": (grade, armour, option), sorted.
    by_grade: Box<[(ShellGrade, bool, ShellOptionId)]>,
    /// Identification, application and the shell upgrade (format 5).
    rules: ShellRules,
}

impl Shells {
    /// Every option, by code.
    #[must_use]
    pub fn options(&self) -> &[ShellOptionDef] {
        &self.options
    }

    /// An option.
    #[must_use]
    pub fn option(&self, id: ShellOptionId) -> Option<&ShellOptionDef> {
        self.options
            .binary_search_by_key(&id, |option| option.id)
            .ok()
            .and_then(|index| self.options.get(index))
    }

    /// The options of a grade for a weapon (`armor` false) or an armour, by code: those with a range at the grade.
    pub fn options_for(&self, grade: ShellGrade, armor: bool) -> impl Iterator<Item = &ShellOptionDef> {
        let start = self.by_grade.partition_point(|&(at, on, _)| (at, on) < (grade, armor));
        self.by_grade
            .get(start..)
            .unwrap_or_default()
            .iter()
            .take_while(move |&&(at, on, _)| (at, on) == (grade, armor))
            .filter_map(|&(_, _, id)| self.option(id))
    }

    /// An option by its name in commands.
    #[must_use]
    pub fn option_named(&self, name: &str) -> Option<&ShellOptionDef> {
        self.options.iter().find(|option| option.option.name() == name)
    }

    /// Every category, in file order.
    #[must_use]
    pub fn categories(&self) -> &[ShellCategory] {
        &self.categories
    }

    /// The draw table of a shell kind, weapon or armour, and rarity.
    #[must_use]
    pub fn draw(&self, shell: ShellKind, armor: bool, rarity: i8) -> Option<&ShellDraw> {
        self.draws
            .iter()
            .find(|draw| draw.shell == shell && draw.armor == armor && draw.rarity == rarity)
    }

    /// Every draw table, in file order.
    #[must_use]
    pub fn draws(&self) -> &[ShellDraw] {
        &self.draws
    }

    /// Identification, application and the shell upgrade (`[identify]`, `[apply]`, `[[upgrade]]`,
    /// `[upgrade_modes]`, `[upgrade_items]`).
    #[must_use]
    pub const fn rules(&self) -> &ShellRules {
        &self.rules
    }

    /// Every item the shell tables name, with its field (for the whole-content check).
    #[must_use]
    pub fn items(&self) -> Vec<(&'static str, u32)> {
        let mut out = Vec::new();
        self.rules.items(&mut out);
        out
    }

    /// The document checked alone (the texts are checked with the whole candidate).
    pub fn check(doc: &ShellsDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let mut options: Vec<ShellOptionDef> = Vec::with_capacity(doc.option.len());
        let mut ids = BTreeSet::new();
        for option in &doc.option {
            if !ids.insert(option.id) {
                let reason = Reason::Duplicate {
                    kind: crate::reload::ContentKind::ShellOption,
                    id: u32::from(option.id),
                };
                problems.push(Problem::new(location.field("option.id"), reason));
                continue;
            }
            let Some(kind) = ShellOption::from_code(option.id) else {
                let reason = Reason::Decode(decode_text(DecodeError::UnknownShellOption(option.id)));
                problems.push(Problem::new(location.field("option.id"), reason));
                continue;
            };
            let ranges: Vec<(ShellGrade, [i32; 2])> = option.ranges.each().collect();
            for &(_, range) in &ranges {
                check_range(range, location.field("option.ranges"), problems);
            }
            options.push(ShellOptionDef {
                id: ShellOptionId::new(option.id),
                option: kind,
                text: option.text,
                armor: option.id >= FIRST_ARMOR_SHELL_OPTION,
                ranges: ranges.into(),
                upgrade_bonus: option.upgrade_bonus,
            });
        }
        options.sort_by_key(|option| option.id);
        let mut categories = Vec::with_capacity(doc.category.len());
        for category in &doc.category {
            let field = location.field("category");
            if categories
                .iter()
                .any(|known: &ShellCategory| *known.name == *category.name)
            {
                problems.push(Problem::new(
                    field.clone(),
                    Reason::DuplicateName(category.name.clone()),
                ));
            }
            let Some(grade) = category.grade else {
                problems.push(Problem::new(location.field("category.grade"), Reason::Missing));
                continue;
            };
            let weights = weights(&category.weights, category.options.len(), &field, problems);
            let mut listed = Vec::with_capacity(category.options.len());
            for (&code, weight) in category.options.iter().zip(weights) {
                let id = ShellOptionId::new(code);
                match options.binary_search_by_key(&id, |option| option.id) {
                    Ok(index) if options.get(index).is_some_and(|option| option.range(grade).is_some()) => {}
                    Ok(_) => problems.push(Problem::new(
                        field.clone(),
                        Reason::NoRange {
                            option: u32::from(code),
                        },
                    )),
                    Err(_) => problems.push(Problem::new(
                        field.clone(),
                        Reason::Unknown {
                            kind: crate::reload::ContentKind::ShellOption,
                            id: u32::from(code),
                        },
                    )),
                }
                listed.push((id, weight));
            }
            categories.push(ShellCategory {
                name: category.name.as_str().into(),
                grade,
                options: listed.into(),
            });
        }
        let mut draws: Vec<ShellDraw> = Vec::with_capacity(doc.draw.len());
        for draw in &doc.draw {
            let field = location.field("draw");
            if draws
                .iter()
                .any(|known| known.shell == draw.shell && known.armor == draw.armor && known.rarity == draw.rarity)
            {
                let name = format!(
                    "{:?} {} {}",
                    draw.shell,
                    if draw.armor { "armor" } else { "weapon" },
                    draw.rarity
                );
                problems.push(Problem::new(field.clone(), Reason::DuplicateName(name)));
            }
            let mut lines = Vec::with_capacity(draw.lines.len());
            for line in &draw.lines {
                match categories.iter().position(|category| *category.name == **line) {
                    Some(index) => lines.push(u16::try_from(index).unwrap_or(u16::MAX)),
                    None => problems.push(Problem::new(field.clone(), Reason::UnknownName(line.clone()))),
                }
            }
            let chances = if draw.chances.is_empty() {
                vec![100; draw.lines.len()]
            } else {
                if draw.chances.len() != draw.lines.len() {
                    problems.push(Problem::new(
                        location.field("draw.chances"),
                        Reason::Weights {
                            weights: draw.chances.len(),
                            options: draw.lines.len(),
                        },
                    ));
                }
                for &chance in &draw.chances {
                    if !(1..=100).contains(&chance) {
                        problems.push(Problem::new(
                            location.field("draw.chances"),
                            Reason::Chance(u32::from(chance)),
                        ));
                    }
                }
                draw.chances.clone()
            };
            draws.push(ShellDraw {
                shell: draw.shell,
                armor: draw.armor,
                rarity: draw.rarity,
                lines: lines.into(),
                chances: chances.into(),
            });
        }
        let mut by_grade: Vec<(ShellGrade, bool, ShellOptionId)> = options
            .iter()
            .flat_map(|option| option.ranges.iter().map(|&(grade, _)| (grade, option.armor, option.id)))
            .collect();
        by_grade.sort_unstable();
        let mut rules = ShellRules {
            identify: doc.identify,
            apply: doc.apply,
            upgrade: doc.upgrade.clone(),
            upgrade_modes: doc.upgrade_modes,
            upgrade_items: doc.upgrade_items,
        };
        rules.check(location, problems);
        (problems.len() == before).then(|| Self {
            options: options.into(),
            categories: categories.into(),
            draws: draws.into(),
            by_grade: by_grade.into(),
            rules,
        })
    }
}

/// `upgrades/runes.toml` as written.
#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RunesDoc {
    /// The most lines a weapon holds.
    #[serde(default)]
    pub weapon: RuneLimits,
    /// The most lines an armour holds.
    #[serde(default)]
    pub armor: RuneLimits,
    /// The rune lines carving can give.
    #[serde(default)]
    pub rune: Vec<RuneDoc>,
    /// The carving steps: what reaching each level draws.
    #[serde(default)]
    pub level: Vec<RuneLevelDoc>,
    /// `[carving]`: which items may be carved (format 5).
    #[serde(default)]
    pub carving: CarvingSides,
    /// `[[step]]`: the cost and rates of each carving attempt (format 5).
    #[serde(default)]
    pub step: Vec<RuneStep>,
    /// `[scrolls]`: the scrolls and tools of carving (format 5).
    #[serde(default)]
    pub scrolls: RuneScrolls,
}

/// The most plain lines and rune powers an item of one side holds.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct RuneLimits {
    /// Plain lines.
    #[serde(default)]
    pub lines: u8,
    /// Rune powers.
    #[serde(default)]
    pub powers: u8,
}

/// A rune line.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RuneDoc {
    /// Its number (`RuneId`).
    pub id: u16,
    /// An armour rune (else a weapon rune).
    #[serde(default)]
    pub armor: bool,
    /// Its BCard, `"<type>.<sub-type>"` (rune powers are 104.4–117.x).
    pub bcard: String,
    /// The first value at each tier, from tier 1, with the client's sign: a line drawn again rises one tier, up to
    /// its last.
    pub first: Vec<i32>,
    /// The second value at each tier; zeros when absent.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub second: Vec<i32>,
    /// How the first value scales; `flat` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub scale: ScaleName,
    /// How the second value scales; `flat` when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub second_scale: ScaleName,
    /// The cast type of the line.
    #[serde(default)]
    pub cast: u8,
    /// A rune power (counted apart from the plain lines).
    #[serde(default)]
    pub power: bool,
    /// Only on a wand (`true`) or never on one (`false`); any weapon when absent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub wand: Option<bool>,
    /// Its weight in the draw.
    #[serde(default = "one")]
    pub weight: u32,
}

const fn one() -> u32 {
    1
}

/// A carving step: reaching this level draws one line of its kind (a new line at tier 1, or a line the item has one
/// tier up), within the side's [`RuneLimits`].
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct RuneLevelDoc {
    /// The carved rune level, from 1.
    pub level: u8,
    /// The step draws a rune power, else a plain line.
    #[serde(default)]
    pub power: bool,
}

/// A rune line, checked.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct RuneDef {
    /// Its number.
    pub id: RuneId,
    /// An armour rune.
    pub armor: bool,
    /// Its BCard.
    pub bcard: BCardId,
    /// The line at each tier, from tier 1, decoded as a rune line.
    pub tiers: Box<[Slot]>,
    /// A rune power.
    pub power: bool,
    /// Only on a wand, never on one, or any.
    pub wand: Option<bool>,
    /// Its weight in the draw.
    pub weight: u32,
}

impl RuneDef {
    /// The line at a tier (from 1), if the rune has that tier.
    #[must_use]
    pub fn at_tier(&self, tier: u8) -> Option<&Slot> {
        self.tiers.get(usize::from(tier.checked_sub(1)?))
    }
}

/// The carved runes of a version ([`crate::reload::ContentPart::Runes`]).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Runes {
    runes: Box<[RuneDef]>,
    levels: Box<[RuneLevelDoc]>,
    /// Weapon, then armour.
    limits: [RuneLimits; 2],
    coverage: Coverage,
    /// The carving attempts' costs and rates (format 5).
    carving: RuneCarving,
}

impl Runes {
    /// Every rune line, by number.
    #[must_use]
    pub fn runes(&self) -> &[RuneDef] {
        &self.runes
    }

    /// A rune line.
    #[must_use]
    pub fn rune(&self, id: RuneId) -> Option<&RuneDef> {
        self.runes
            .binary_search_by_key(&id, |rune| rune.id)
            .ok()
            .and_then(|index| self.runes.get(index))
    }

    /// The carving steps, by level (the index "runes by level").
    #[must_use]
    pub fn levels(&self) -> &[RuneLevelDoc] {
        &self.levels
    }

    /// The most lines an item of a side holds.
    #[must_use]
    pub fn limits(&self, armor: bool) -> RuneLimits {
        self.limits[usize::from(armor)]
    }

    /// The carving step of a level.
    #[must_use]
    pub fn level(&self, level: u8) -> Option<&RuneLevelDoc> {
        self.levels
            .binary_search_by_key(&level, |at| at.level)
            .ok()
            .and_then(|index| self.levels.get(index))
    }

    /// How often the rune lines use each server id (each rune once).
    #[must_use]
    pub const fn coverage(&self) -> &Coverage {
        &self.coverage
    }

    /// The highest carved level.
    #[must_use]
    pub fn max_level(&self) -> u8 {
        self.levels.last().map_or(0, |level| level.level)
    }

    /// The carving attempts' costs and rates (`[carving]`, `[[step]]`, `[scrolls]`).
    #[must_use]
    pub const fn carving(&self) -> &RuneCarving {
        &self.carving
    }

    /// Every item the carving tables name, with its field (for the whole-content check).
    #[must_use]
    pub fn items(&self) -> Vec<(&'static str, u32)> {
        let mut out = Vec::new();
        self.carving.items(&mut out);
        out
    }

    /// The document checked alone.
    pub fn check(doc: &RunesDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let field = location.field("rune");
        let mut runes: Vec<RuneDef> = Vec::with_capacity(doc.rune.len());
        let mut coverage = Coverage::new();
        for rune in &doc.rune {
            if runes.iter().any(|known| known.id.get() == rune.id) {
                let reason = Reason::Duplicate {
                    kind: crate::reload::ContentKind::Rune,
                    id: u32::from(rune.id),
                };
                problems.push(Problem::new(location.field("rune.id"), reason));
                continue;
            }
            if rune.first.is_empty() || (!rune.second.is_empty() && rune.second.len() != rune.first.len()) {
                problems.push(Problem::new(
                    field.clone(),
                    Reason::Tiers {
                        id: u32::from(rune.id),
                        tiers: u8::try_from(rune.first.len()).unwrap_or(u8::MAX),
                    },
                ));
                continue;
            }
            // Each tier is its own line; the rune is counted once in the coverage report.
            let mut counted = Coverage::new();
            let mut lines = Vec::with_capacity(rune.first.len());
            for (index, &first) in rune.first.iter().enumerate() {
                let second = rune.second.get(index).copied().unwrap_or(0);
                let written = (rune.bcard.as_str(), first, second, rune.scale, rune.second_scale);
                let sink = if index == 0 { &mut coverage } else { &mut counted };
                if let Some(line) = slot(
                    written,
                    rune.cast,
                    Container::Rune,
                    location,
                    "rune.bcard",
                    sink,
                    problems,
                ) {
                    lines.push(line);
                }
            }
            let Some(bcard) = lines.first().map(|line| line.raw.id) else {
                continue;
            };
            runes.push(RuneDef {
                id: RuneId::new(rune.id),
                armor: rune.armor,
                bcard,
                tiers: lines.into(),
                power: rune.power,
                wand: rune.wand,
                weight: rune.weight,
            });
        }
        runes.sort_by_key(|rune| rune.id);
        for armor in [false, true] {
            let mut lines = runes.iter().filter(|rune| rune.armor == armor);
            if lines.clone().next().is_some() && lines.all(|rune| rune.weight == 0) {
                problems.push(Problem::new(field.clone(), Reason::NoDraw));
            }
        }
        let mut levels = doc.level.clone();
        levels.sort_by_key(|level| level.level);
        for pair in levels.windows(2) {
            if let [a, b] = pair
                && a.level == b.level
            {
                problems.push(Problem::new(
                    location.field("level.level"),
                    Reason::DuplicateName(a.level.to_string()),
                ));
            }
        }
        if levels.iter().any(|level| level.level == 0) {
            problems.push(Problem::new(location.field("level"), Reason::Zero));
        }
        let mut carving = RuneCarving {
            carving: doc.carving,
            step: doc.step.clone(),
            scrolls: doc.scrolls.clone(),
        };
        carving.check(location, problems);
        (problems.len() == before).then(|| Self {
            runes: runes.into(),
            levels: levels.into(),
            limits: [doc.weapon, doc.armor],
            coverage,
            carving,
        })
    }
}

/// `upgrades/cellons.toml` as written.
#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CellonsDoc {
    /// The options.
    #[serde(default)]
    pub option: Vec<CellonOptionDoc>,
    /// `[[cost]]`: the cellon item and gold of each level (format 5).
    #[serde(default)]
    pub cost: Vec<CellonCost>,
    /// The rate of success by the lines a jewel holds (format 5).
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub chances: Vec<u16>,
    /// The cellon eraser (format 5).
    #[serde(default)]
    pub eraser: u32,
}

/// A cellon option.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct CellonOptionDoc {
    /// The client's option code (`CellonOptionId`; its name in commands is the code's, `effects::CellonOption::name`).
    pub id: u8,
    /// Its text: a key of `texts/<lang>/client.txt`.
    pub text: u32,
    /// The first cellon level that has the option; 1 when absent.
    #[serde(default = "first_level", skip_serializing_if = "is_first_level")]
    pub from_level: u8,
    /// Its range per cellon level, from `from_level`: `[least, most]`.
    pub ranges: Vec<[i32; 2]>,
}

const fn first_level() -> u8 {
    1
}

#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if takes a reference"
)]
const fn is_first_level(level: &u8) -> bool {
    *level == 1
}

/// A cellon option, checked.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct CellonOptionDef {
    /// Its code.
    pub id: CellonOptionId,
    /// The option its code is: its name in commands, and what a line of it decodes to (`effects::decode::cellon`).
    pub option: CellonOption,
    /// Its text key.
    pub text: u32,
    /// The first cellon level that has it.
    pub from_level: u8,
    /// Its range per cellon level, from `from_level`.
    pub ranges: Box<[[i32; 2]]>,
}

impl CellonOptionDef {
    /// Its range at a cellon level (from 1), if the level has the option.
    #[must_use]
    pub fn range(&self, level: u8) -> Option<[i32; 2]> {
        let index = level.checked_sub(self.from_level)?;
        self.ranges.get(usize::from(index)).copied()
    }
}

/// The cellon options of a version ([`crate::reload::ContentPart::Cellons`]).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Cellons {
    options: Box<[CellonOptionDef]>,
    /// The costs and chances (format 5).
    costs: CellonCosts,
}

impl Cellons {
    /// Every option, by code.
    #[must_use]
    pub fn options(&self) -> &[CellonOptionDef] {
        &self.options
    }

    /// An option.
    #[must_use]
    pub fn option(&self, id: CellonOptionId) -> Option<&CellonOptionDef> {
        self.options
            .binary_search_by_key(&id, |option| option.id)
            .ok()
            .and_then(|index| self.options.get(index))
    }

    /// The costs and chances of adding a cellon (`[[cost]]`, `chances`, `eraser`).
    #[must_use]
    pub const fn costs(&self) -> &CellonCosts {
        &self.costs
    }

    /// Every item the cost tables name, with its field (for the whole-content check).
    #[must_use]
    pub fn items(&self) -> Vec<(&'static str, u32)> {
        let mut out = Vec::new();
        self.costs.items(&mut out);
        out
    }

    /// The document checked alone.
    pub fn check(doc: &CellonsDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let mut options: Vec<CellonOptionDef> = Vec::with_capacity(doc.option.len());
        for option in &doc.option {
            if options.iter().any(|known| known.id.get() == option.id) {
                let reason = Reason::Duplicate {
                    kind: crate::reload::ContentKind::CellonOption,
                    id: u32::from(option.id),
                };
                problems.push(Problem::new(location.field("option.id"), reason));
                continue;
            }
            for &range in &option.ranges {
                check_range(range, location.field("option.ranges"), problems);
            }
            let Some(kind) = CellonOption::from_code(option.id) else {
                let reason = Reason::Decode(decode_text(DecodeError::UnknownCellonOption(option.id)));
                problems.push(Problem::new(location.field("option.id"), reason));
                continue;
            };
            if option.from_level == 0 {
                problems.push(Problem::new(location.field("option.from_level"), Reason::Zero));
            }
            options.push(CellonOptionDef {
                id: CellonOptionId::new(option.id),
                option: kind,
                text: option.text,
                from_level: option.from_level,
                ranges: option.ranges.as_slice().into(),
            });
        }
        options.sort_by_key(|option| option.id);
        let mut costs = CellonCosts {
            cost: doc.cost.clone(),
            chances: doc.chances.clone(),
            eraser: doc.eraser,
        };
        costs.check(location, problems);
        (problems.len() == before).then(|| Self {
            options: options.into(),
            costs,
        })
    }
}

/// `upgrades/tattoos.toml` as written.
#[derive(Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TattoosDoc {
    /// The designs.
    #[serde(default)]
    pub tattoo: Vec<TattooDoc>,
    /// `[learn]` (format 5).
    #[serde(default)]
    pub learn: TattooLearn,
    /// `[[step]]` (format 5).
    #[serde(default)]
    pub step: Vec<TattooStep>,
    /// `[change]` (format 5).
    #[serde(default)]
    pub change: TattooChange,
}

/// A tattoo design. Source: reference server, tattoo options (the design's item, its cast and its skills).
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct TattooDoc {
    /// The design's item (its `ItemVnum` is the design's ID).
    pub item: u32,
    /// The client's cast ID of the tattoo.
    #[serde(default)]
    pub cast: u16,
    /// The skills a tattoo of this design can be.
    pub skills: Vec<u16>,
}

/// A tattoo design, checked.
#[derive(Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct TattooDef {
    /// The design's item.
    pub item: ItemVnum,
    /// The client's cast ID.
    pub cast: u16,
    /// Its skills, in file order.
    pub skills: Box<[SkillVnum]>,
}

/// The tattoo designs of a version ([`crate::reload::ContentPart::Tattoos`]), with the index of designs by skill.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Tattoos {
    designs: Box<[TattooDef]>,
    /// (skill, position of its design), sorted.
    by_skill: Box<[(SkillVnum, u32)]>,
    /// Learning, upgrading and changing (format 5).
    costs: TattooCosts,
}

impl Tattoos {
    /// Every design, by item.
    #[must_use]
    pub fn designs(&self) -> &[TattooDef] {
        &self.designs
    }

    /// A design.
    #[must_use]
    pub fn design(&self, item: ItemVnum) -> Option<&TattooDef> {
        self.designs
            .binary_search_by_key(&item, |design| design.item)
            .ok()
            .and_then(|index| self.designs.get(index))
    }

    /// Learning, upgrading and changing tattoos (`[learn]`, `[[step]]`, `[change]`).
    #[must_use]
    pub const fn costs(&self) -> &TattooCosts {
        &self.costs
    }

    /// Every item the cost tables name, with its field (for the whole-content check).
    #[must_use]
    pub fn items(&self) -> Vec<(&'static str, u32)> {
        let mut out = Vec::new();
        self.costs.items(&mut out);
        out
    }

    /// The design a tattoo skill belongs to (the index "tattoo designs by skill").
    #[must_use]
    pub fn design_of_skill(&self, skill: SkillVnum) -> Option<&TattooDef> {
        let index = self.by_skill.binary_search_by_key(&skill, |&(skill, _)| skill).ok()?;
        let &(_, design) = self.by_skill.get(index)?;
        self.designs.get(usize::try_from(design).ok()?)
    }

    /// The document checked alone (its items and skills are checked with the whole candidate).
    pub fn check(doc: &TattoosDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let mut designs: Vec<TattooDef> = Vec::with_capacity(doc.tattoo.len());
        for tattoo in &doc.tattoo {
            if designs.iter().any(|known| known.item.get() == tattoo.item) {
                let reason = Reason::Duplicate {
                    kind: crate::reload::ContentKind::Tattoo,
                    id: tattoo.item,
                };
                problems.push(Problem::new(location.field("tattoo.item"), reason));
                continue;
            }
            if tattoo.skills.is_empty() {
                problems.push(Problem::new(location.field("tattoo.skills"), Reason::Missing));
            }
            designs.push(TattooDef {
                item: ItemVnum::new(tattoo.item),
                cast: tattoo.cast,
                skills: tattoo.skills.iter().copied().map(SkillVnum::new).collect(),
            });
        }
        designs.sort_by_key(|design| design.item);
        let mut by_skill: Vec<(SkillVnum, u32)> = Vec::new();
        for (position, design) in (0u32..).zip(&designs) {
            for &skill in &design.skills {
                by_skill.push((skill, position));
            }
        }
        by_skill.sort_unstable();
        for pair in by_skill.windows(2) {
            if let [(a, _), (b, _)] = pair
                && a == b
            {
                problems.push(Problem::new(
                    location.field("tattoo.skills"),
                    Reason::DuplicateName(format!("skill {a}")),
                ));
            }
        }
        let mut costs = TattooCosts {
            learn: doc.learn.clone(),
            step: doc.step.clone(),
            change: doc.change.clone(),
        };
        costs.check(location, problems);
        (problems.len() == before).then(|| Self {
            designs: designs.into(),
            by_skill: by_skill.into(),
            costs,
        })
    }
}

/// Refuses a range whose least value is above its most.
fn check_range([least, most]: [i32; 2], location: Location, problems: &mut Vec<Problem>) {
    if least > most {
        let reason = Reason::Inverted {
            min: i64::from(least),
            max: i64::from(most),
        };
        problems.push(Problem::new(location, reason));
    }
}

/// The weights of `count` options: as written, or all 1; no option, a list of another length, or one with every
/// weight 0, is refused.
fn weights(written: &[u32], count: usize, location: &Location, problems: &mut Vec<Problem>) -> Vec<u32> {
    if written.is_empty() {
        if count == 0 {
            // Nothing to draw from.
            problems.push(Problem::new(location.clone(), Reason::NoDraw));
        }
        return vec![1; count];
    }
    if written.len() != count {
        problems.push(Problem::new(
            location.clone(),
            Reason::Weights {
                weights: written.len(),
                options: count,
            },
        ));
    } else if written.iter().all(|&weight| weight == 0) {
        problems.push(Problem::new(location.clone(), Reason::NoDraw));
    }
    let mut weights = written.to_vec();
    weights.resize(count, 0);
    weights
}

/// The effect slots of every tattoo skill decoded as a tattoo (`effects::Container::Tattoo`: passive while held, a
/// proc by the slot's cast type; `docs/spec/combat/effects.md` §3.2), so the stat sheet reads a tattoo's effects as
/// they act, not as a skill's per-cast effects. A derived index of the skills and the tattoo designs: rebuilt when
/// either changes (`docs/spec/content/format.md` §2, `upgrades/tattoos.toml`).
#[derive(Debug, Default, PartialEq, Eq)]
pub struct TattooEffects {
    /// (skill, its slots as a tattoo), sorted by skill; a design's skill the content lacks has none.
    skills: Box<[(SkillVnum, Box<[Slot]>)]>,
}

impl TattooEffects {
    /// Counts every decoded tattoo slot's server ID into `coverage`.
    pub fn count_into(&self, coverage: &mut Coverage) {
        for (_, slots) in &self.skills {
            for slot in slots {
                coverage.count(slot.raw.server_id());
            }
        }
    }

    /// The slots of every skill of `tattoos` that `skill` finds, decoded as a tattoo and counted in `coverage`.
    pub fn build<'s>(
        tattoos: &Tattoos,
        skill: impl Fn(SkillVnum) -> Option<&'s [Slot]>,
        coverage: &mut Coverage,
    ) -> Self {
        let mut skills: Vec<(SkillVnum, Box<[Slot]>)> = Vec::new();
        for &(id, _) in tattoos.by_skill.iter() {
            // A skill two designs name is refused with the whole document; it is decoded once.
            if skills.last().is_some_and(|(last, _)| *last == id) {
                continue;
            }
            let Some(slots) = skill(id) else { continue };
            let decoded: Box<[Slot]> = slots
                .iter()
                .filter_map(|slot| {
                    let container = Container::Tattoo {
                        cast: effects::CastType::from_code(slot.cast),
                    };
                    // The values are typed alike in every container: a slot its skill decoded decodes here too.
                    let decoded = effects::decode(slot.raw, container).ok()?;
                    coverage.count(slot.raw.server_id());
                    Some(Slot { decoded, ..*slot })
                })
                .collect();
            skills.push((id, decoded));
        }
        Self { skills: skills.into() }
    }

    /// A tattoo skill's slots, decoded as a tattoo; `None` for a skill no design names, or one the content lacks.
    #[must_use]
    pub fn get(&self, skill: SkillVnum) -> Option<&[Slot]> {
        let index = self.skills.binary_search_by_key(&skill, |(id, _)| *id).ok()?;
        self.skills.get(index).map(|(_, slots)| &**slots)
    }

    /// Every tattoo skill and its slots, by skill.
    pub fn iter(&self) -> impl Iterator<Item = (SkillVnum, &[Slot])> {
        self.skills.iter().map(|(skill, slots)| (*skill, &**slots))
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        size_of_val(&*self.skills)
            + self
                .skills
                .iter()
                .map(|(_, slots)| size_of_val(&**slots))
                .sum::<usize>()
    }
}

impl Shells {
    /// The bytes it holds on the heap: its options with their ranges, categories with their names and options, draws
    /// with their lines and chances, and the index by grade.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        size_of_val(&*self.options)
            + self
                .options
                .iter()
                .map(|option| size_of_val(&*option.ranges))
                .sum::<usize>()
            + size_of_val(&*self.categories)
            + self
                .categories
                .iter()
                .map(|category| category.name.len() + size_of_val(&*category.options))
                .sum::<usize>()
            + size_of_val(&*self.draws)
            + self
                .draws
                .iter()
                .map(|draw| size_of_val(&*draw.lines) + size_of_val(&*draw.chances))
                .sum::<usize>()
            + size_of_val(&*self.by_grade)
            + self.rules.heap_bytes()
    }
}

impl Runes {
    /// The bytes it holds on the heap: its runes with their tiers, the carving steps and its coverage counts.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        size_of_val(&*self.runes)
            + self.runes.iter().map(|rune| size_of_val(&*rune.tiers)).sum::<usize>()
            + size_of_val(&*self.levels)
            + effects::ServerId::COUNT * size_of::<u32>()
            + self.carving.heap_bytes()
    }
}

impl Cellons {
    /// The bytes it holds on the heap: its options and their ranges.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        size_of_val(&*self.options)
            + self
                .options
                .iter()
                .map(|option| size_of_val(&*option.ranges))
                .sum::<usize>()
            + self.costs.heap_bytes()
    }
}

impl Tattoos {
    /// The bytes it holds on the heap: its designs with their skills, and the index by skill.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        size_of_val(&*self.designs)
            + self
                .designs
                .iter()
                .map(|design| size_of_val(&*design.skills))
                .sum::<usize>()
            + size_of_val(&*self.by_skill)
            + self.costs.heap_bytes()
    }
}
