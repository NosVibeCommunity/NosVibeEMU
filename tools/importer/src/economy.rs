//! `importer reference-data`, Phase 7: the reference data's upgrade tables into the tables format 5 adds (decisions
//! D143–D150 of `docs/plan/phase-7.md`; `docs/spec/content/import.md` §18). Converted once (D69's rule), then ours.
//!
//! Each upgrade file also holds tables that live in the reference server's code (the scrolls, amulets and protection
//! items, the cellon chances, the identification and application of shells, the card blessing, free scrolls and
//! wings looks): those are written by hand in the destination and kept. This conversion replaces only the parts the
//! reference data holds, in a destination file that exists (a missing one is not written, its hand-written tables come
//! first); a reference file that is absent leaves its part as the destination has it.
//!
//! | Reference file (`systems/`) | Becomes |
//! |---|---|
//! | `upgrade_normal_item_configuration.yaml`, `upgrade_phenomenal_item_configuration.yaml` | `upgrades/equipment.toml` `[[upgrade]]`, `[[upgrade_heroic]]` |
//! | `gambling_configuration.yaml` | `upgrades/equipment.toml` `[rarity]` gold, materials, success, weights |
//! | `item_sum_configuration.yaml` | `upgrades/equipment.toml` `[[sum]]` |
//! | `perfume_configuration.yaml` | `upgrades/equipment.toml` `[perfume]` bands (the heroic bands from the code's formula) |
//! | `carve_rune/carve_rune_{weapon,armor}_upgrade_configuration.yaml` | `upgrades/runes.toml` `[carving]` but the super premium bonus when absent, `[[step]]` |
//! | `cellon_configuration.yaml` (`price`) | `upgrades/cellons.toml` `[[cost]]` |
//! | `tattoo/tattoo_add_configuration.yaml`, `tattoo/tattoo_upgrade_configuration.yaml` | `upgrades/tattoos.toml` `[learn]` gold and materials, `[[step]]` |
//! | `sp_upgrade_configuration.yaml` | `specialists.toml` `[[upgrade]]` and the soul groups of `[[card_group]]` |
//! | `sp_perfection_configuration.yaml` | `specialists.toml` `[[perfection]]`, `[perfection_weights]`, `[[stones]]` and their groups |
//! | `sp_upgrade_buff_configuration.yaml` | `specialists.toml` `[[upgrade_buff]]` |
//! | second reference server: `shell_upgrade_configuration.yaml`, `shell_option_type_configuration.yaml` (`upgrade_bonus`) | `upgrades/shells.toml` `[[upgrade]]`, the powerful mode's rates, each option's `upgrade_bonus` |
//!
//! The items the reference server's code names for a row (the cella and soul gems of the equipment upgrade, the river
//! sand of the sum, the feathers and full moons of the card upgrade, the limited copies of its scrolls, the cellon of
//! each level) are the constants below.

use crate::reference::Files;
use crate::upgrades::yaml::{self, Node};
use content::{
    CardGroup, CardStones, CardUpgradeStep, Content, GroupMaterial, Material, PerfectionStep, PerfectionWeights,
    PerfumeBand, PerfumeRow, RaritySuccess, RarityWeight, SpecialistsDoc, SumStep, UpgradeBuff, UpgradeStep,
};
use ids::{CardId, ItemVnum};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use toml::{Table, Value};

/// The cella (reference server: `ItemVnums.CELLA`): every equipment upgrade and gamble spends it.
const CELLA: u32 = 1014;
/// The soul gem of an equipment upgrade below +5, and the complete one from +5 (`SOUL_GEM`, `COMPLETE_SOUL_GEM`).
const SOUL_GEMS: [u32; 2] = [1015, 1016];
/// The upgrade from which the complete soul gem is spent.
const COMPLETE_GEM_FROM: u8 = 5;
/// River sand, of the glove and boot sum (`RIVER_SAND`).
const RIVER_SAND: u32 = 1027;
/// The feather and the full moon of the card upgrade (`ANGEL_FEATHER`, `FULL_MOON_CRYSTAL`).
const FEATHER: u32 = 2282;
const FULL_MOON: u32 = 1030;
/// The card upgrade scrolls and their limited copies, tried first (`SCROLL_SP_*` and `*_LIMITED`).
const CARD_SCROLLS: [(u32, u32); 2] = [(1363, 9463), (1364, 9464)];
/// The cellon of level 1; level n is this plus n − 1 (`CELLON_1` … `CELLON_10`).
const CELLON_FIRST: u32 = 1017;
/// The heroic perfume cost: rarity × this + the item's level perfumes, and the gold (reference: its perfume handler
/// overrides the table for heroic items).
const HEROIC_PERFUMES_PER_RARITY: u16 = 40;
const HEROIC_PERFUME_GOLD: u32 = 100_000;
/// The rarities a heroic item may have when perfumed.
const HEROIC_RARITIES: std::ops::RangeInclusive<i8> = 0..=8;

/// The other folders the conversion reads.
#[derive(Clone, Copy, Default)]
pub struct Others<'a> {
    /// The destination content folder: the upgrade files whose hand-written tables are kept.
    pub destination: Option<&'a dyn Files>,
    /// The second reference server's content folder: its shell upgrade (owner, `docs/plan/phase-7.md` question 2).
    pub second: Option<&'a dyn Files>,
}

/// What the conversion made.
#[derive(Default)]
pub struct Economy {
    /// The files, by relative path.
    pub files: BTreeMap<String, Vec<u8>>,
    /// The report.
    pub report: String,
}

/// A reference file, when it exists: `None` when it does not (its part is kept), an error when it does not parse.
fn optional(files: &dyn Files, path: &str, errors: &mut Vec<String>) -> Option<Node> {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    if !files
        .list(folder)
        .is_ok_and(|names| names.iter().any(|known| known == name))
    {
        return None;
    }
    match files
        .read(path)
        .and_then(|text| yaml::parse(&text).map_err(|error| error.to_string()))
    {
        Ok(node) => Some(node),
        Err(error) => {
            errors.push(format!("{path}: {error}"));
            None
        }
    }
}

/// An integer key (`1_000_000` as written in places), or an error naming it.
fn num<T: TryFrom<i64> + Default>(node: &Node, key: &str, path: &str, errors: &mut Vec<String>) -> T {
    let value = node
        .get(key)
        .and_then(Node::text)
        .and_then(|text| text.replace('_', "").parse::<i64>().ok());
    match value.map(T::try_from) {
        Some(Ok(value)) => value,
        Some(Err(_)) => {
            errors.push(format!("{path}: `{key}` is out of range"));
            T::default()
        }
        None => {
            errors.push(format!("{path}: `{key}` is missing or not an integer"));
            T::default()
        }
    }
}

/// An optional integer key.
fn num_or<T: TryFrom<i64> + Default>(node: &Node, key: &str, path: &str, errors: &mut Vec<String>) -> T {
    if node.get(key).is_none() {
        return T::default();
    }
    num(node, key, path, errors)
}

/// A list of `{ vnum, amount }` (or `{ item_vnum, amount }`) as materials, each item checked against the content.
fn materials(list: Option<&Node>, content: &Content, path: &str, errors: &mut Vec<String>) -> Vec<Material> {
    let mut out = Vec::new();
    for row in list.map(Node::items).unwrap_or_default() {
        let key = if row.get("vnum").is_some() { "vnum" } else { "item_vnum" };
        let item: u32 = num(row, key, path, errors);
        let amount: u16 = num(row, "amount", path, errors);
        if content.item(ItemVnum::new(item)).is_none() {
            errors.push(format!("{path}: item {item} is not in the content"));
        }
        out.push(Material { item, amount });
    }
    out
}

/// A list's items, or an error when the key is not a list.
fn list<'a>(node: &'a Node, key: &str, path: &str, errors: &mut Vec<String>) -> &'a [Node] {
    match node.get(key) {
        Some(Node::Seq(items)) => items,
        _ => {
            errors.push(format!("{path}: `{key}` is not a list"));
            &[]
        }
    }
}

/// A list of rows as a TOML array (a macro: the rows' trait is serde's, which this crate does not name).
macro_rules! rows {
    ($rows:expr) => {
        Value::Array(
            $rows
                .iter()
                .map(|row| Value::try_from(row).unwrap_or_else(|_| Value::Table(Table::new())))
                .collect(),
        )
    };
}

/// The section `key` of a table, made when missing.
fn section<'a>(table: &'a mut Table, key: &str) -> &'a mut Table {
    let entry = table
        .entry(key.to_owned())
        .or_insert_with(|| Value::Table(Table::new()));
    if !entry.is_table() {
        *entry = Value::Table(Table::new());
    }
    match entry {
        Value::Table(table) => table,
        _ => unreachable!("made a table above"),
    }
}

/// Converts the upgrade tables into the destination's files.
///
/// # Errors
///
/// Every reference file that cannot be read or lacks a key, every item a row names that the content lacks.
pub fn convert(files: &dyn Files, content: &Content, others: Others<'_>) -> Result<Economy, Vec<String>> {
    let mut errors = Vec::new();
    let mut economy = Economy::default();
    equipment(files, content, &mut economy, &mut errors);
    if let Some(destination) = others.destination {
        let edits: [(&str, Edit<'_>); 4] = [
            ("upgrades/runes.toml", &|table, report, errors| {
                runes(files, content, table, report, errors)
            }),
            ("upgrades/cellons.toml", &|table, report, errors| {
                cellons(files, content, table, report, errors)
            }),
            ("upgrades/tattoos.toml", &|table, report, errors| {
                tattoos(files, content, table, report, errors)
            }),
            ("upgrades/shells.toml", &|table, report, errors| {
                shells(others.second, content, table, report, errors)
            }),
        ];
        for (path, edit) in edits {
            merge(destination, path, edit, &mut economy, &mut errors);
        }
    } else {
        let _ = writeln!(
            economy.report,
            "upgrades: the shell, rune, cellon and tattoo tables not converted (no destination folder)"
        );
    }
    if errors.is_empty() { Ok(economy) } else { Err(errors) }
}

/// An edit of a destination table: true when it changed something.
type Edit<'a> = &'a dyn Fn(&mut Table, &mut String, &mut Vec<String>) -> bool;

/// Reads a destination file, applies `edit`, writes it back with its header comment.
fn merge(destination: &dyn Files, path: &str, edit: Edit<'_>, economy: &mut Economy, errors: &mut Vec<String>) {
    let (folder, name) = path.rsplit_once('/').unwrap_or(("", path));
    if !destination
        .list(folder)
        .is_ok_and(|names| names.iter().any(|known| known == name))
    {
        let _ = writeln!(
            economy.report,
            "{path}: not written, the destination has none (its hand-written tables come first)"
        );
        return;
    }
    let text = match destination.read(path) {
        Ok(text) => text,
        Err(error) => {
            errors.push(error);
            return;
        }
    };
    let mut table: Table = match text.parse() {
        Ok(table) => table,
        Err(error) => {
            errors.push(format!("{path} (destination): {error}"));
            return;
        }
    };
    if !edit(&mut table, &mut economy.report, errors) {
        return;
    }
    let header: Vec<&str> = text
        .lines()
        .take_while(|line| line.starts_with('#'))
        .map(|line| line.trim_start_matches('#').trim_start())
        .collect();
    match crate::tables::write(&header.join("\n"), toml::to_string(&table)) {
        Ok(out) => {
            economy.files.insert(path.to_owned(), out.into_bytes());
        }
        Err(error) => errors.push(format!("{path}: {error}")),
    }
}

/// `upgrades/equipment.toml`: the destination's document with the reference data's tables.
fn equipment(files: &dyn Files, content: &Content, economy: &mut Economy, errors: &mut Vec<String>) {
    let paths = [
        "systems/upgrade_normal_item_configuration.yaml",
        "systems/upgrade_phenomenal_item_configuration.yaml",
        "systems/gambling_configuration.yaml",
        "systems/item_sum_configuration.yaml",
        "systems/perfume_configuration.yaml",
    ];
    let nodes: Vec<Option<Node>> = paths.iter().map(|path| optional(files, path, errors)).collect();
    if nodes.iter().all(Option::is_none) {
        return;
    }
    if !content.upgrade_rules().is_present() {
        let _ = writeln!(
            economy.report,
            "{}: not written, the destination has none (its hand-written tables come first)",
            content::EQUIPMENT_FILE
        );
        return;
    }
    let mut doc = content.upgrade_rules().doc().clone();
    let mut parts = Vec::new();
    for (at, heroic) in [(0, false), (1, true)] {
        let Some(node) = &nodes[at] else { continue };
        let path = paths[at];
        // The heroic file's rates are in parts of 1,000 (its +9 row: 230 fixed, 760 fail, 1 % success; read in parts
        // of 10,000 it would succeed 90 % of the time), the normal file's in parts of 10,000 (council P7B U8).
        let scale: u16 = if heroic { 10 } else { 1 };
        let rate = |row: &Node, key: &str, errors: &mut Vec<String>| -> u16 {
            let value: u16 = num(row, key, path, errors);
            value.checked_mul(scale).unwrap_or_else(|| {
                errors.push(format!("{path}: `{key}` is out of range"));
                0
            })
        };
        let table: Vec<UpgradeStep> = node
            .items()
            .iter()
            .map(|row| {
                let upgrade: u8 = num(row, "upgrade", path, errors);
                let gem = if upgrade < COMPLETE_GEM_FROM {
                    SOUL_GEMS[0]
                } else {
                    SOUL_GEMS[1]
                };
                UpgradeStep {
                    upgrade,
                    fixed: rate(row, "up_fix", errors),
                    fail: rate(row, "up_fail", errors),
                    gold: num(row, "gold", path, errors),
                    materials: [(CELLA, "cella"), (gem, "gem")]
                        .into_iter()
                        .map(|(item, key)| Material {
                            item,
                            amount: num(row, key, path, errors),
                        })
                        .filter(|material| material.amount > 0)
                        .collect(),
                }
            })
            .collect();
        parts.push(format!(
            "{} {}",
            if heroic { "upgrade_heroic" } else { "upgrade" },
            table.len()
        ));
        if heroic {
            doc.upgrade_heroic = table;
        } else {
            doc.upgrade = table;
        }
    }
    if let Some(node) = &nodes[2] {
        let path = paths[2];
        let rarity = &mut doc.rarity;
        rarity.gold = num(node, "gold_price", path, errors);
        rarity.materials = vec![Material {
            item: CELLA,
            amount: num(node, "cella_used", path, errors),
        }];
        rarity.success = list(node, "gambling_success", path, errors)
            .iter()
            .map(|row| RaritySuccess {
                rarity: num(row, "from_rarity", path, errors),
                rate: num(row, "success_chance", path, errors),
            })
            .collect();
        rarity.weights = list(node, "gambling_rarities", path, errors)
            .iter()
            .map(|row| RarityWeight {
                rarity: num(row, "rarity", path, errors),
                weight: num(row, "chance", path, errors),
            })
            .collect();
        parts.push(format!(
            "rarity success {}, weights {}",
            rarity.success.len(),
            rarity.weights.len()
        ));
    }
    if let Some(node) = &nodes[3] {
        let path = paths[3];
        doc.sum = node
            .items()
            .iter()
            .map(|row| {
                let success: u16 = num(row, "success_chance", path, errors);
                SumStep {
                    upgrade: num(row, "sum_upgrade", path, errors),
                    gold: num(row, "gold", path, errors),
                    materials: vec![Material {
                        item: RIVER_SAND,
                        amount: num(row, "river_sand", path, errors),
                    }],
                    // In percent in the reference data.
                    success: success.saturating_mul(100),
                }
            })
            .collect();
        parts.push(format!("sum {}", doc.sum.len()));
    }
    if let Some(node) = &nodes[4] {
        let path = paths[4];
        let mut bands = Vec::new();
        let mut empty = 0;
        for row in node.items() {
            let perfumes: Vec<PerfumeRow> = row
                .get("perfumes")
                .map(Node::items)
                .unwrap_or_default()
                .iter()
                .map(|cost| PerfumeRow {
                    rarity: num(cost, "rarity", path, errors),
                    amount: num(cost, "perfumes", path, errors),
                })
                .collect();
            // A band without a row refuses the perfume, as no band does.
            if perfumes.is_empty() {
                empty += 1;
                continue;
            }
            bands.push(PerfumeBand {
                min_level: num(row, "min_level", path, errors),
                max_level: num(row, "max_level", path, errors),
                heroic: row.get("is_hero").and_then(Node::text) == Some("true"),
                gold: num(row, "gold", path, errors),
                perfumes,
            });
        }
        // Heroic items: the reference's handler ignores its table (rarity × 40 + level perfumes, 100,000 gold), one
        // band per heroic level the content's items have.
        let levels: BTreeSet<u8> = content
            .items()
            .iter()
            .filter(|item| item.stats().heroic && item.stats().slot.is_some())
            .map(|item| item.stats().level)
            .collect();
        bands.retain(|band| !band.heroic);
        for level in &levels {
            bands.push(PerfumeBand {
                min_level: *level,
                max_level: *level,
                heroic: true,
                gold: HEROIC_PERFUME_GOLD,
                perfumes: HEROIC_RARITIES
                    .map(|rarity| PerfumeRow {
                        rarity,
                        amount: u16::from(rarity.unsigned_abs()) * HEROIC_PERFUMES_PER_RARITY + u16::from(*level),
                    })
                    .filter(|row| row.amount > 0)
                    .collect(),
            });
        }
        parts.push(format!(
            "perfume bands {} (left out without a row {empty}; heroic {})",
            bands.len(),
            levels.len()
        ));
        doc.perfume.band = bands;
    }
    let _ = writeln!(economy.report, "{}: {}", content::EQUIPMENT_FILE, parts.join(", "));
    match crate::tables::write(EQUIPMENT_HEADER, toml::to_string(&doc)) {
        Ok(text) => {
            economy
                .files
                .insert(content::EQUIPMENT_FILE.to_owned(), text.into_bytes());
        }
        Err(error) => errors.push(format!("{}: {error}", content::EQUIPMENT_FILE)),
    }
}

const EQUIPMENT_HEADER: &str = "The equipment upgrade rules (docs/spec/content/format.md §2, D143–D146 of \
docs/plan/phase-7.md). Rates are parts of 10,000.\nWritten by hand once from the reference server's code \
([protection], [rarity] scroll and amulets,\n[partner_conversion], [perfume] item); the upgrade, rarity, sum and \
perfume tables converted once from its data\nby `importer reference-data` (docs/spec/content/import.md §18). Ours \
from then on.";

/// `upgrades/runes.toml`: `[carving]` and `[[step]]`.
fn runes(
    files: &dyn Files,
    content: &Content,
    table: &mut Table,
    report: &mut String,
    errors: &mut Vec<String>,
) -> bool {
    let mut steps = Vec::new();
    let mut converted = [false; 2];
    for (armor, side) in [(false, "weapon"), (true, "armor")] {
        let path = format!("systems/carve_rune/carve_rune_{side}_upgrade_configuration.yaml");
        let Some(node) = optional(files, &path, errors) else {
            continue;
        };
        converted[usize::from(armor)] = true;
        let carving = section(section(table, "carving"), side);
        carving.insert(
            "min_level".into(),
            Value::Integer(num::<i64>(&node, "item_level_minimum", &path, errors)),
        );
        carving.insert(
            "heroic".into(),
            Value::Boolean(node.get("needs_hero").and_then(Node::text) == Some("true")),
        );
        carving.insert(
            "premium_bonus".into(),
            Value::Integer(num::<i64>(&node, "premium_scroll_chance", &path, errors)),
        );
        if node.get("super_premium_scroll_chance").is_some() {
            carving.insert(
                "super_premium_bonus".into(),
                Value::Integer(num::<i64>(&node, "super_premium_scroll_chance", &path, errors)),
            );
        }
        for row in list(&node, "upgrades", &path, errors) {
            steps.push(content::RuneStep {
                armor,
                level: num(row, "upgrade", &path, errors),
                fail: num(row, "fail", &path, errors),
                ruin: num(row, "ruin", &path, errors),
                gold: num(row, "gold", &path, errors),
                materials: materials(row.get("required_items"), content, &path, errors),
            });
        }
    }
    if converted == [false; 2] {
        return false;
    }
    let _ = writeln!(report, "upgrades/runes.toml: carving steps {}", steps.len());
    // The steps of a side whose file is absent are the destination's.
    let mut rows = rows!(steps);
    if let (Some(Value::Array(kept)), Value::Array(new)) = (table.get("step"), &mut rows) {
        let side = |row: &Value| usize::from(row.get("armor").and_then(Value::as_bool).unwrap_or(false));
        new.extend(kept.iter().filter(|row| !converted[side(row)]).cloned());
    }
    table.insert("step".into(), rows);
    true
}

/// `upgrades/cellons.toml`: `[[cost]]`.
fn cellons(
    files: &dyn Files,
    content: &Content,
    table: &mut Table,
    report: &mut String,
    errors: &mut Vec<String>,
) -> bool {
    let path = "systems/cellon_configuration.yaml";
    let Some(node) = optional(files, path, errors) else {
        return false;
    };
    let mut costs = Vec::new();
    for row in list(&node, "options", path, errors) {
        let level: u8 = num(row, "cellon_level", path, errors);
        let item = CELLON_FIRST + u32::from(level.saturating_sub(1));
        if level == 0 || content.item(ItemVnum::new(item)).is_none() {
            errors.push(format!(
                "{path}: the cellon of level {level} ({item}) is not in the content"
            ));
        }
        costs.push(content::CellonCost {
            level,
            item,
            gold: num(row, "price", path, errors),
        });
    }
    let _ = writeln!(report, "upgrades/cellons.toml: costs {}", costs.len());
    table.insert("cost".into(), rows!(costs));
    true
}

/// `upgrades/tattoos.toml`: `[learn]` gold and materials, `[[step]]`.
fn tattoos(
    files: &dyn Files,
    content: &Content,
    table: &mut Table,
    report: &mut String,
    errors: &mut Vec<String>,
) -> bool {
    let mut changed = false;
    let path = "systems/tattoo/tattoo_add_configuration.yaml";
    if let Some(node) = optional(files, path, errors) {
        changed = true;
        let learn = section(table, "learn");
        learn.insert("gold".into(), Value::Integer(num::<i64>(&node, "gold", path, errors)));
        learn.insert(
            "materials".into(),
            rows!(materials(node.get("required_items"), content, path, errors)),
        );
    }
    let path = "systems/tattoo/tattoo_upgrade_configuration.yaml";
    if let Some(node) = optional(files, path, errors) {
        changed = true;
        let steps: Vec<content::TattooStep> = node
            .items()
            .iter()
            .map(|row| content::TattooStep {
                upgrade: num(row, "upgrade", path, errors),
                fail: num(row, "fail", path, errors),
                downgrade: num(row, "downgrade", path, errors),
                gold: num(row, "gold", path, errors),
                materials: materials(row.get("required_items"), content, path, errors),
            })
            .collect();
        let _ = writeln!(report, "upgrades/tattoos.toml: steps {}", steps.len());
        table.insert("step".into(), rows!(steps));
    }
    changed
}

/// `upgrades/shells.toml`: the second reference server's shell upgrade and `upgrade_bonus` per option.
fn shells(
    second: Option<&dyn Files>,
    content: &Content,
    table: &mut Table,
    report: &mut String,
    errors: &mut Vec<String>,
) -> bool {
    let Some(files) = second else {
        let _ = writeln!(
            report,
            "upgrades/shells.toml: the shell upgrade not converted (no second reference folder given)"
        );
        return false;
    };
    let path = "systems/shell_upgrade_configuration.yaml";
    let Some(node) = optional(files, path, errors) else {
        errors.push(format!("{path}: missing in the second reference folder"));
        return false;
    };
    let steps: Vec<content::ShellUpgradeStep> = list(&node, "upgrades", path, errors)
        .iter()
        .map(|row| content::ShellUpgradeStep {
            weight: num(row, "upgrade", path, errors),
            fail: num(row, "fail", path, errors),
            downgrade: num(row, "ruin", path, errors),
            gold: num(row, "gold", path, errors),
            materials: materials(row.get("required_items"), content, path, errors),
        })
        .collect();
    table.insert("upgrade".into(), rows!(steps));
    let powerful = section(section(table, "upgrade_modes"), "powerful");
    for (key, ours) in [
        ("premium_scroll_additional_chance", "success_bonus"),
        ("premium_scroll_required_gold_reduction", "gold_reduction"),
        ("premium_scroll_no_item_consume_chance", "keep_materials"),
    ] {
        powerful.insert(ours.into(), Value::Integer(num::<i64>(&node, key, path, errors)));
    }
    // `upgrade_bonus` of each option, by its code (the comment of its `- id:` line).
    let path = "systems/shell_option_type_configuration.yaml";
    let (Ok(text), Some(options)) = (files.read(path), optional(files, path, errors)) else {
        errors.push(format!("{path}: missing in the second reference folder"));
        return false;
    };
    let mut codes: BTreeMap<&str, i64> = BTreeMap::new();
    for line in text.lines() {
        if let Some((name, code)) = line
            .trim_start_matches('\u{feff}')
            .strip_prefix("- id:")
            .and_then(|rest| rest.split_once('#'))
            && let Ok(code) = code.trim().parse()
        {
            codes.insert(name.trim(), code);
        }
    }
    let mut bonuses: BTreeMap<i64, i64> = BTreeMap::new();
    for option in options.items() {
        let name = option.get("id").and_then(Node::text).unwrap_or_default();
        let Some(&code) = codes.get(name) else {
            errors.push(format!("{path}: option {name} has no code"));
            continue;
        };
        if option.get("upgrade_bonus").is_some() {
            bonuses.insert(code, num(option, "upgrade_bonus", path, errors));
        }
    }
    let mut set = 0;
    let mut without = Vec::new();
    if let Some(Value::Array(rows)) = table.get_mut("option") {
        for row in rows.iter_mut().filter_map(Value::as_table_mut) {
            let code = row.get("id").and_then(Value::as_integer).unwrap_or(-1);
            match bonuses.get(&code) {
                Some(&bonus) => {
                    row.insert("upgrade_bonus".into(), Value::Integer(bonus));
                    set += 1;
                }
                None => without.push(code.to_string()),
            }
        }
    }
    let _ = writeln!(
        report,
        "upgrades/shells.toml: upgrade steps {} (second reference), upgrade_bonus on {set} options{}",
        steps.len(),
        if without.is_empty() {
            String::new()
        } else {
            format!(" (none for {})", without.join(", "))
        }
    );
    true
}

/// The card tables of `specialists.toml` (called by `crate::tables` on the destination's document).
pub fn cards(
    files: &dyn Files,
    content: &Content,
    doc: &mut SpecialistsDoc,
    report: &mut String,
    errors: &mut Vec<String>,
) {
    let card = |vnum: u32| content.item(ItemVnum::new(vnum)).is_some();
    let mut missing: BTreeSet<u32> = BTreeSet::new();
    let mut groups: Vec<CardGroup> = Vec::new();
    // A group per distinct card list, named by its role and order; the cards the content lacks left out.
    let mut group = |prefix: &str, cards: Vec<u32>, missing: &mut BTreeSet<u32>| -> Option<String> {
        let mut kept: Vec<u32> = Vec::new();
        for vnum in cards {
            if !card(vnum) {
                missing.insert(vnum);
            } else if !kept.contains(&vnum) {
                kept.push(vnum);
            }
        }
        if kept.is_empty() {
            return None;
        }
        if let Some(known) = groups.iter().find(|known| known.cards == kept) {
            return Some(known.name.clone());
        }
        let name = format!(
            "{prefix}_{}",
            groups.iter().filter(|known| known.name.starts_with(prefix)).count() + 1
        );
        groups.push(CardGroup {
            name: name.clone(),
            cards: kept,
        });
        Some(name)
    };
    let vnums = |node: &Node, key: &str, path: &str, errors: &mut Vec<String>| -> Vec<u32> {
        node.get(key)
            .map(Node::items)
            .unwrap_or_default()
            .iter()
            .filter_map(|vnum| match vnum.int().and_then(|vnum| u32::try_from(vnum).ok()) {
                Some(vnum) => Some(vnum),
                None => {
                    errors.push(format!("{path}: `{key}` holds a value that is not a vnum"));
                    None
                }
            })
            .collect()
    };
    let mut parts = Vec::new();
    let mut missing_buffs: Vec<String> = Vec::new();
    let path = "systems/sp_upgrade_configuration.yaml";
    if let Some(node) = optional(files, path, errors) {
        let mut steps = Vec::new();
        for row in node.items() {
            let range = row.get("sp_upgrade_range").cloned().unwrap_or(Node::Seq(Vec::new()));
            let upgrade: u8 = num(&range, "minimum", path, errors);
            let scroll: u32 = num(row, "scroll_vnum", path, errors);
            let scrolls = CARD_SCROLLS
                .iter()
                .find(|(own, _)| *own == scroll)
                .map_or_else(|| vec![scroll], |&(own, limited)| vec![limited, own]);
            let mut souls = Vec::new();
            for soul in row.get("special_items_needed").map(Node::items).unwrap_or_default() {
                let cards = vnums(soul, "sp_vnums", path, errors);
                let item: u32 = num(soul, "item_vnum", path, errors);
                let amount: u16 = num(soul, "amount", path, errors);
                if !card(item) {
                    errors.push(format!("{path}: item {item} is not in the content"));
                }
                if cards.is_empty() {
                    souls.push(GroupMaterial {
                        group: None,
                        item,
                        amount,
                    });
                } else if let Some(name) = group("souls", cards, &mut missing) {
                    souls.push(GroupMaterial {
                        group: Some(name),
                        item,
                        amount,
                    });
                }
            }
            let materials = [(FEATHER, "feather_needed"), (FULL_MOON, "full_moons_needed")]
                .into_iter()
                .map(|(item, key)| Material {
                    item,
                    amount: num_or(row, key, path, errors),
                })
                .filter(|material| material.amount > 0)
                .collect();
            steps.push(CardUpgradeStep {
                upgrade,
                level: num_or(row, "sp_level_needed", path, errors),
                success: num(row, "success_chance", path, errors),
                destroy: num_or(row, "destroy_chance", path, errors),
                gold: num(row, "gold_needed", path, errors),
                materials,
                souls,
                scrolls,
            });
        }
        parts.push(format!("upgrade steps {}", steps.len()));
        doc.upgrade = steps;
    }
    let path = "systems/sp_perfection_configuration.yaml";
    if let Some(node) = optional(files, path, errors) {
        doc.perfection = list(&node, "perf_upgrade_configurations", path, errors)
            .iter()
            .map(|row| {
                let range = row
                    .get("sp_perf_upgrade_range")
                    .cloned()
                    .unwrap_or(Node::Seq(Vec::new()));
                let points = row.get("stat_amount_range").cloned().unwrap_or(Node::Seq(Vec::new()));
                let success: u16 = num(row, "success_chance", path, errors);
                PerfectionStep {
                    from: num(&range, "minimum", path, errors),
                    to: num(&range, "maximum", path, errors),
                    gold: num(row, "gold_needed", path, errors),
                    stones: num(row, "stones_needed", path, errors),
                    // In percent in the reference data.
                    success: success.saturating_mul(100),
                    points: [
                        num(&points, "minimum", path, errors),
                        num(&points, "maximum", path, errors),
                    ],
                }
            })
            .collect();
        let weights = node
            .get("stat_probability_configuration")
            .cloned()
            .unwrap_or(Node::Seq(Vec::new()));
        doc.perfection_weights = PerfectionWeights {
            attack: num(&weights, "Attack", path, errors),
            defence: num(&weights, "Defense", path, errors),
            element: num(&weights, "Element", path, errors),
            hp_mp: num(&weights, "HpMp", path, errors),
            fire: num(&weights, "ResistanceFire", path, errors),
            water: num(&weights, "ResistanceWater", path, errors),
            light: num(&weights, "ResistanceLight", path, errors),
            dark: num(&weights, "ResistanceDark", path, errors),
        };
        let mut stones = Vec::new();
        for link in list(&node, "sp_stones_links", path, errors) {
            let item: u32 = num(link, "stone_vnum", path, errors);
            if !card(item) {
                errors.push(format!("{path}: stone {item} is not in the content"));
            }
            if let Some(name) = group("stones", vnums(link, "sp_vnums", path, errors), &mut missing) {
                stones.push(CardStones { group: name, item });
            }
        }
        parts.push(format!(
            "perfection steps {}, stones {}",
            doc.perfection.len(),
            stones.len()
        ));
        doc.stones = stones;
    }
    let path = "systems/sp_upgrade_buff_configuration.yaml";
    if let Ok(text) = files.read(path) {
        // `18:` and its buff on the next line: pairs of numbers.
        let words: Vec<&str> = text
            .lines()
            .map(|line| line.split('#').next().unwrap_or_default())
            .flat_map(str::split_whitespace)
            .collect();
        let mut buffs = Vec::new();
        for pair in words.chunks(2) {
            let parsed = match pair {
                [upgrade, buff] => upgrade
                    .trim_start_matches('\u{feff}')
                    .strip_suffix(':')
                    .and_then(|upgrade| upgrade.parse::<u8>().ok())
                    .zip(buff.parse::<u16>().ok()),
                _ => None,
            };
            match parsed {
                Some((upgrade, buff)) if content.card(CardId::new(buff)).is_some() => {
                    buffs.push(UpgradeBuff { upgrade, card: buff })
                }
                Some((upgrade, buff)) => missing_buffs.push(format!("+{upgrade}: card {buff}")),
                None => errors.push(format!("{path}: `{}` is not `<upgrade>: <buff>`", pair.join(" "))),
            }
        }
        parts.push(format!("upgrade buffs {}", buffs.len()));
        if !missing_buffs.is_empty() {
            let _ = writeln!(
                report,
                "left out, specialist upgrade buffs: the card is not in the content ({})\n  {}",
                missing_buffs.len(),
                missing_buffs.join(", ")
            );
        }
        doc.upgrade_buff = buffs;
    }
    if parts.is_empty() {
        return;
    }
    // The groups of the tables not converted this time are kept.
    for known in &doc.card_group {
        let used = doc.stones.iter().any(|row| row.group == known.name)
            || doc
                .upgrade
                .iter()
                .any(|step| step.souls.iter().any(|soul| soul.group.as_deref() == Some(&known.name)));
        if used && !groups.iter().any(|group| group.name == known.name) {
            groups.push(known.clone());
        }
    }
    doc.card_group = groups;
    let _ = writeln!(
        report,
        "specialist cards: {}, card groups {}",
        parts.join(", "),
        doc.card_group.len()
    );
    if !missing.is_empty() {
        let missing: Vec<String> = missing.iter().map(u32::to_string).collect();
        let _ = writeln!(
            report,
            "left out, specialist card groups: the card is not in the content ({})\n  {}",
            missing.len(),
            missing.join(", ")
        );
    }
}
