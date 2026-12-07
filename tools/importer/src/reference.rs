//! `importer reference-data`: the reference server's placements of monsters and NPCs and its map drops into
//! `spawns/<map>.toml` and `drops/maps.toml`, and its specialist and companion lists into `specialists.toml` and
//! `companions.toml` (`crate::tables`, Phase 6) (decision D80 of `docs/plan/phase-5.md`: server data the client does not
//! hold, converted once (D69's rule), then ours; `docs/spec/content/import.md` §15). The monsters' own drop lists are
//! the client's (owner, 2026-12-06: `importer game-data` writes `drops/monsters/`); the reference server's per-monster
//! lists are only compared with them, in the report.
//!
//! Read from the reference content folder: `systems/map_monster_placement/map_<n>_monsters.yaml`,
//! `systems/map_npc_placement/map_<n>_npc.yaml`, `systems/global_drops/*.yaml`, and for the comparison
//! `definitions/monsters/<vnum>.yaml` (`drops`). Checked against the destination content (its maps, grids, monsters and
//! items): a row the content would refuse is left out and listed in the report, never written.

use crate::gamedata::write;
use crate::upgrades::yaml::{self, Node};
use content::{CellPos, Content, MapDropDoc, MapDropsDoc, MonsterSpawnDoc, NpcSpawnDoc, ShopDoc};
use ids::{ItemVnum, MapId, MonsterVnum};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;
use toml::Table;

/// The monster placements' folder.
pub const MONSTER_PLACEMENTS: &str = "systems/map_monster_placement";
/// The NPC placements' folder.
pub const NPC_PLACEMENTS: &str = "systems/map_npc_placement";
/// The monster definitions' folder (their drop lists, compared with the client's).
pub const MONSTER_DEFINITIONS: &str = "definitions/monsters";
/// The map drops' folder.
pub const GLOBAL_DROPS: &str = "systems/global_drops";
/// The unit of a map drop's chance (its kill handler rolls 0 to 10,000).
pub const MAP_CHANCE_IN: u32 = 10_000;
/// The folders a conversion needs, each with at least one YAML file (`.yaml` or `.yml`, as every reader takes).
pub const REQUIRED: [&str; 4] = [MONSTER_PLACEMENTS, NPC_PLACEMENTS, MONSTER_DEFINITIONS, GLOBAL_DROPS];
/// What this command replaces whole in the content: the placements, their shops and the map drops.
pub const OWNED: [&str; 3] = [content::SPAWNS_FOLDER, content::SHOPS_FOLDER, content::MAP_DROPS_FILE];

content::declare_reads!(
    /// What the conversion reads of the destination: the grids its placements stand on.
    struct Grids {
        MapGrid: ReadAtUse,
    }
);

/// The reference content folder, read by relative path.
pub trait Files {
    /// The names of the files in a folder, sorted (none when it does not exist).
    ///
    /// # Errors
    ///
    /// A message when the folder cannot be read.
    fn list(&self, folder: &str) -> Result<Vec<String>, String>;

    /// The text of a file.
    ///
    /// # Errors
    ///
    /// A message when the file cannot be read.
    fn read(&self, relative: &str) -> Result<String, String>;
}

/// What a conversion made: the files and the report.
#[derive(Debug, Default)]
pub struct Converted {
    /// The files, by relative path.
    pub files: BTreeMap<String, Vec<u8>>,
    /// The report: counts, every row left out and why, the fields not converted, the drop comparison.
    pub report: String,
}

/// Why a row is left out.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum LeftOut {
    MissingField,
    NoMap,
    NotMonster,
    OutsideGrid,
    Blocked,
    Direction,
    Disabled,
    NoItem,
    Chance,
    Amount,
    NoMaps,
    BothShops,
    NoSkill,
    Price,
    EmptyTab,
    NoRows,
    NoMaterial,
    AmbiguousNpc,
    NpcNotPlaced,
}

impl LeftOut {
    const fn text(self) -> &'static str {
        match self {
            Self::MissingField => "a field is missing",
            Self::NoMap => "the map is not in the content",
            Self::NotMonster => "the vnum is not a monster of the content",
            Self::OutsideGrid => "the cell is outside the grid",
            Self::Blocked => "the cell is blocked",
            Self::Direction => "the direction is outside 0-7",
            Self::Disabled => "it is disabled",
            Self::NoItem => "the item is not in the content",
            Self::Chance => "the chance is outside 1 to its unit",
            Self::Amount => "the amount is 0",
            Self::NoMaps => "none of its maps is in the content",
            Self::BothShops => "the placement has an item shop and a skill shop: the item shop is left out",
            Self::NoSkill => "the skill is not in the content",
            Self::Price => "the price is not above 0",
            Self::EmptyTab => "the tab has no row left",
            Self::NoRows => "the shop has no row left",
            Self::NoMaterial => "a material is not in the content, or its amount is 0, or it has none",
            Self::AmbiguousNpc => "its NPC's number is several placements' (renumbered)",
            Self::NpcNotPlaced => "its NPC placement is not converted",
        }
    }
}

/// The report's lists: what was left out, by reason, and the fields not converted.
#[derive(Default)]
pub(crate) struct Notes {
    left_out: BTreeMap<&'static str, BTreeMap<LeftOut, Vec<String>>>,
    fields: BTreeMap<(&'static str, String), u32>,
    /// Placements given a new number: their number was another's (the reference data numbers placements per map).
    renumbered: BTreeMap<&'static str, Vec<String>>,
}

impl Notes {
    pub(crate) fn leave(&mut self, what: &'static str, why: LeftOut, row: String) {
        self.left_out.entry(what).or_default().entry(why).or_default().push(row);
    }

    pub(crate) fn field(&mut self, what: &'static str, key: &str) {
        *self.fields.entry((what, key.to_owned())).or_default() += 1;
    }
}

/// Converts the reference content `files` against the destination `content`.
///
/// # Errors
///
/// Every file that cannot be read or parsed, one line each: nothing is written then.
pub fn convert(files: &dyn Files, content: &Content) -> Result<Converted, Vec<String>> {
    convert_with(files, content, crate::economy::Others::default())
}

/// [`convert`], with the upgrade tables of Phase 7 (`crate::economy`): the destination folder's upgrade files keep
/// their hand-written tables, and the second reference folder gives the shell upgrade.
///
/// # Errors
///
/// As [`convert`].
pub fn convert_with(
    files: &dyn Files,
    content: &Content,
    others: crate::economy::Others<'_>,
) -> Result<Converted, Vec<String>> {
    let mut errors = Vec::new();
    // Every input is required: a missing folder (a mistyped source) would otherwise read as no placements and no map
    // drops, and the import would empty `spawns/` and `drops/maps.toml`.
    for folder in REQUIRED {
        match files.list(folder) {
            Ok(names) if names.iter().any(|name| is_yaml(name)) => {}
            Ok(_) => errors.push(format!(
                "{folder}: missing or without a .yaml or .yml file (is the folder the reference content's root?)"
            )),
            Err(error) => errors.push(error),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut notes = Notes::default();
    // The specialist and companion lists (Phase 6, `crate::tables`).
    let tables = match crate::tables::convert(files, content) {
        Ok(tables) => Some(tables),
        Err(mut problems) => {
            errors.append(&mut problems);
            None
        }
    };
    let (spawns, shops, numbers) = placements(files, content, &mut notes, &mut errors);
    let recipes = crate::shops::recipes(files, content, &numbers, &mut notes, &mut errors);
    let raw_drops = monster_drops(files, &mut errors);
    let map_drops = map_drops(files, content, &mut notes, &mut errors);
    let economy = match crate::economy::convert(files, content, others) {
        Ok(economy) => Some(economy),
        Err(mut problems) => {
            errors.append(&mut problems);
            None
        }
    };
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut converted = Converted::default();
    let mut report = String::new();
    let (mut monsters, mut npcs) = (0, 0);
    for (map, (on_monsters, on_npcs)) in &spawns {
        monsters += on_monsters.len();
        npcs += on_npcs.len();
        let header = format!(
            "The placements of map {map}: converted once from the reference data (importer reference-data,\n\
             docs/spec/content/import.md §15); ours from then on. Respawn times are the monsters' own unless written."
        );
        let mut text = write::tables("monster", &header, &monster_tables(on_monsters), &SPAWN_ORDER);
        if on_monsters.is_empty() {
            text = write::tables("npc", &header, &npc_tables(on_npcs), &SPAWN_ORDER);
        } else {
            text.push_str(&write::tables("npc", "", &npc_tables(on_npcs), &SPAWN_ORDER));
        }
        converted.files.insert(content::spawns_path(*map), text.into_bytes());
    }
    let _ = writeln!(
        report,
        "placements: {monsters} monsters and {npcs} npcs on {} maps",
        spawns.len()
    );
    let doc = MapDropsDoc {
        chance_in: MAP_CHANCE_IN,
        drop: map_drops,
    };
    let header = "The map drops: converted once from the reference data (importer reference-data,\n\
                  docs/spec/content/import.md §15); ours from then on. A chance is in `chance_in`; numbered in the\n\
                  reference file's order.";
    if let Ok(table) = Table::try_from(&doc)
        && let Ok(text) = write::document(header, &table, &[("drop", &["id", "item", "chance", "amount", "maps"])])
    {
        converted
            .files
            .insert(content::MAP_DROPS_FILE.to_owned(), text.into_bytes());
    }
    let _ = writeln!(report, "map drops: {} (chance in {MAP_CHANCE_IN})", doc.drop.len());
    compare(&raw_drops, content, &mut report);
    let (mut item_shops, mut skill_shops, mut signs, mut rows) = (0, 0, 0, 0);
    for (map, on_map) in &shops {
        for shop in on_map {
            let skills: usize = shop.tab.iter().map(|tab| tab.skills.len()).sum();
            let items: usize = shop.tab.iter().map(|tab| tab.items.len()).sum();
            if skills > 0 {
                skill_shops += 1;
            } else if items > 0 {
                item_shops += 1;
            } else {
                signs += 1;
            }
            rows += skills + items;
        }
        converted.files.insert(
            content::shops_path(*map),
            crate::shops::shops_document(map.get(), on_map).into_bytes(),
        );
    }
    let _ = writeln!(
        report,
        "shops: {item_shops} item shops, {skill_shops} skill shops and {signs} signs only on {} maps, {rows} rows",
        shops.len()
    );
    match &recipes {
        Some(doc) => {
            converted.files.insert(
                content::RECIPES_FILE.to_owned(),
                crate::shops::recipes_document(doc).into_bytes(),
            );
            let _ = writeln!(report, "recipes: {}", doc.recipe.len());
        }
        None => {
            let _ = writeln!(
                report,
                "recipes: {} has no list, recipes.toml kept",
                crate::shops::RECIPES
            );
        }
    }
    for (what, reasons) in &notes.left_out {
        for (why, rows) in reasons {
            let _ = writeln!(report, "left out, {what}: {} ({})", why.text(), rows.len());
            for row in rows {
                let _ = writeln!(report, "  {row}");
            }
        }
    }
    for (what, rows) in &notes.renumbered {
        let _ = writeln!(
            report,
            "renumbered, {what}: the number was an earlier map's placement's ({})",
            rows.len()
        );
        for row in rows {
            let _ = writeln!(report, "  {row}");
        }
    }
    for ((what, key), count) in &notes.fields {
        let _ = writeln!(report, "not converted, {what}: {key} ({count})");
    }
    if let Some(tables) = tables {
        report.push_str(&tables.report);
        converted.files.extend(tables.files);
    }
    if let Some(economy) = economy {
        report.push_str(&economy.report);
        converted.files.extend(economy.files);
    }
    converted.report = report;
    Ok(converted)
}

/// The order of a placement's keys.
const SPAWN_ORDER: [&str; 10] = [
    "id",
    "vnum",
    "x",
    "y",
    "dir",
    "moves",
    "respawn",
    "dialog",
    "effect",
    "effect_delay",
];

fn monster_tables(docs: &[MonsterSpawnDoc]) -> Vec<Table> {
    docs.iter().filter_map(|doc| Table::try_from(doc).ok()).collect()
}

fn npc_tables(docs: &[NpcSpawnDoc]) -> Vec<Table> {
    docs.iter().filter_map(|doc| Table::try_from(doc).ok()).collect()
}

/// Whether a file name is a YAML file's: the one rule of the preflight and of every reader (the portal import's too).
fn is_yaml(name: &str) -> bool {
    name.ends_with(".yaml") || name.ends_with(".yml")
}

/// The map of a placement file: `map_<n>_monsters.yaml`, `map_<n>_npc.yaml`.
fn file_map(name: &str) -> Option<u16> {
    name.strip_prefix("map_")?.split('_').next()?.parse().ok()
}

/// The placements of the maps, by map.
type Placements = BTreeMap<MapId, (Vec<MonsterSpawnDoc>, Vec<NpcSpawnDoc>)>;

/// The shops of the maps, by map.
type Shops = BTreeMap<MapId, Vec<ShopDoc>>;
/// The numbers given to the placements that had each reference NPC number.
type Numbers = BTreeMap<u32, Vec<u32>>;

/// An NPC placement accepted, with its shop and the number the reference data gave it.
struct Npc {
    doc: NpcSpawnDoc,
    shop: Option<ShopDoc>,
    number: u32,
}

/// The placements per map, each checked against the content: the map exists, the vnum is a monster, the cell is
/// inside the grid and walkable, the id is new for its kind, the direction is 0-7. With them, the NPCs' shops by map
/// and, for the recipes, the numbers given to each reference NPC number.
fn placements(
    files: &dyn Files,
    content: &Content,
    notes: &mut Notes,
    errors: &mut Vec<String>,
) -> (Placements, Shops, Numbers) {
    let mut maps: Placements = BTreeMap::new();
    let mut shops: BTreeMap<MapId, Vec<ShopDoc>> = BTreeMap::new();
    let mut numbers: BTreeMap<u32, Vec<u32>> = BTreeMap::new();
    for (folder, list_key, npc) in [(MONSTER_PLACEMENTS, "monsters", false), (NPC_PLACEMENTS, "npcs", true)] {
        let what = if npc { "npc placements" } else { "monster placements" };
        let names = match files.list(folder) {
            Ok(names) => names,
            Err(error) => {
                errors.push(error);
                continue;
            }
        };
        // The kind's placements as accepted, in map order, renumbered below where a number repeats.
        let mut accepted_monsters: Vec<(MapId, MonsterSpawnDoc, String)> = Vec::new();
        let mut accepted_npcs: Vec<(MapId, Npc, String)> = Vec::new();
        let mut names: Vec<&String> = names.iter().filter(|name| is_yaml(name)).collect();
        names.sort_by_key(|name| (file_map(name), name.as_str()));
        for name in names {
            let path = format!("{folder}/{name}");
            let Some(node) = parse(files, &path, errors) else {
                continue;
            };
            let Some(number) = file_map(name) else {
                errors.push(format!("{path}: not named map_<n>_..."));
                continue;
            };
            let Some(entries) = shaped(&node, &path, &["map_id", list_key], list_key, errors) else {
                continue;
            };
            match node.get("map_id").map(Node::int) {
                Some(Some(id)) if id == i64::from(number) => {}
                Some(Some(_)) => {
                    errors.push(format!("{path}: its map_id is not the map its name gives"));
                    continue;
                }
                Some(None) => {
                    errors.push(format!("{path}: `map_id` is not a number"));
                    continue;
                }
                None => {
                    errors.push(format!("{path}: no `map_id`"));
                    continue;
                }
            }
            let map = MapId::new(number);
            let def = content.view::<Grids>().grid(map);
            for entry in entries {
                let int = |key: &str| entry.get(key).and_then(Node::int);
                let (id_key, x_key, y_key) = if npc {
                    ("map_npc_id", "pos_x", "pos_y")
                } else {
                    ("map_monster_id", "map_x", "map_y")
                };
                let fields = (int(id_key), int("vnum"), int(x_key), int(y_key));
                let row = format!(
                    "{name}: id {}, vnum {}, at {}, {}",
                    shown(fields.0),
                    shown(fields.1),
                    shown(fields.2),
                    shown(fields.3)
                );
                let (Some(id), Some(vnum), Some(x), Some(y)) = fields else {
                    notes.leave(what, LeftOut::MissingField, row);
                    continue;
                };
                let (Ok(id), Ok(vnum), Ok(x), Ok(y)) = (
                    u32::try_from(id),
                    u32::try_from(vnum),
                    u16::try_from(x),
                    u16::try_from(y),
                ) else {
                    notes.leave(what, LeftOut::MissingField, row);
                    continue;
                };
                let known: &[&str] = if npc {
                    &[
                        "map_npc_id",
                        "vnum",
                        "pos_x",
                        "pos_y",
                        "direction_facing",
                        "can_move",
                        "dialog_id",
                        "effect_vnum",
                        "effect_delay",
                        "is_disabled",
                        "item_shop",
                        "skill_shop",
                    ]
                } else {
                    &[
                        "map_monster_id",
                        "vnum",
                        "map_x",
                        "map_y",
                        "position",
                        "can_move",
                        "is_disabled",
                    ]
                };
                if let Node::Map(entries) = entry {
                    for (key, _) in entries.iter().filter(|(key, _)| !known.contains(&key.as_str())) {
                        notes.field(what, key);
                    }
                }
                let flag = |key: &str| entry.get(key).and_then(Node::text).map(|text| text == "true");
                let direction = int(if npc { "direction_facing" } else { "position" });
                let reason = if flag("is_disabled") == Some(true) {
                    Some(LeftOut::Disabled)
                } else if def.is_none() {
                    Some(LeftOut::NoMap)
                } else if content.monster(MonsterVnum::new(vnum)).is_none() {
                    Some(LeftOut::NotMonster)
                } else if direction.is_some_and(|dir| !(0..=i64::from(content::MAX_DIR)).contains(&dir)) {
                    Some(LeftOut::Direction)
                } else {
                    def.and_then(|grid| match grid.cell(CellPos::new(x, y)) {
                        None => Some(LeftOut::OutsideGrid),
                        Some(cell) if !cell.is_walkable() => Some(LeftOut::Blocked),
                        Some(_) => None,
                    })
                };
                if let Some(reason) = reason {
                    if npc && (entry.get("item_shop").is_some() || entry.get("skill_shop").is_some()) {
                        notes.leave("shops", LeftOut::NpcNotPlaced, row.clone());
                    }
                    notes.leave(what, reason, row);
                    continue;
                }
                let dir = direction.and_then(|dir| u8::try_from(dir).ok());
                let positive = |key: &str| {
                    int(key)
                        .and_then(|value| u32::try_from(value).ok())
                        .filter(|&value| value > 0)
                };
                if npc {
                    let doc = NpcSpawnDoc {
                        id,
                        vnum,
                        x,
                        y,
                        dir: dir.unwrap_or(0),
                        moves: flag("can_move").unwrap_or(false),
                        dialog: positive("dialog_id"),
                        effect: positive("effect_vnum"),
                        effect_delay: positive("effect_delay"),
                    };
                    let shop = crate::shops::shop(entry, content, &row, notes);
                    accepted_npcs.push((map, Npc { doc, shop, number: id }, row));
                } else {
                    let doc = MonsterSpawnDoc {
                        id,
                        vnum,
                        x,
                        y,
                        dir: dir.unwrap_or(content::MONSTER_DIR),
                        moves: flag("can_move").unwrap_or(true),
                        respawn: None,
                    };
                    accepted_monsters.push((map, doc, row));
                }
            }
        }
        let mut renumbered = Vec::new();
        renumber(&mut accepted_monsters, |doc| &mut doc.id, &mut renumbered);
        renumber(&mut accepted_npcs, |npc| &mut npc.doc.id, &mut renumbered);
        if !renumbered.is_empty() {
            notes.renumbered.insert(what, renumbered);
        }
        for (map, doc, _) in accepted_monsters {
            maps.entry(map).or_default().0.push(doc);
        }
        for (map, npc, _) in accepted_npcs {
            numbers.entry(npc.number).or_default().push(npc.doc.id);
            if let Some(mut shop) = npc.shop {
                shop.npc = npc.doc.id;
                shops.entry(map).or_default().push(shop);
            }
            maps.entry(map).or_default().1.push(npc.doc);
        }
    }
    for (monsters, npcs) in maps.values_mut() {
        monsters.sort_by_key(|doc| doc.id);
        npcs.sort_by_key(|doc| doc.id);
    }
    for on_map in shops.values_mut() {
        on_map.sort_by_key(|shop| shop.npc);
    }
    (maps, shops, numbers)
}

/// Gives each placement whose number an earlier one (in map order) has a new number: the next above the highest,
/// in order. Each such placement is listed with its new number.
fn renumber<T>(rows: &mut [(MapId, T, String)], id: fn(&mut T) -> &mut u32, renumbered: &mut Vec<String>) {
    let mut next = rows
        .iter_mut()
        .map(|(_, doc, _)| *id(doc))
        .max()
        .map_or(1, |most| most.saturating_add(1));
    let mut seen: BTreeSet<u32> = BTreeSet::new();
    for (_, doc, row) in rows.iter_mut() {
        let number = id(doc);
        if !seen.insert(*number) {
            *number = next;
            seen.insert(next);
            renumbered.push(format!("{row}: now {next}"));
            next = next.saturating_add(1);
        }
    }
}

/// The list under `list` of a file's top-level mapping, checked for its shape: the file is a mapping of the keys
/// `known` only (a misspelled key is refused, not read as missing), `list` is there and is a non-empty sequence of
/// mappings. The reference data has no empty list in any file the conversion reads: an empty or missing one is a
/// broken source, which would otherwise replace placements or map drops with less. `None` with the error noted.
fn shaped<'a>(node: &'a Node, path: &str, known: &[&str], list: &str, errors: &mut Vec<String>) -> Option<&'a [Node]> {
    let Node::Map(keys) = node else {
        errors.push(format!("{path}: not a mapping of keys"));
        return None;
    };
    if let Some((key, _)) = keys.iter().find(|(key, _)| !known.contains(&key.as_str())) {
        errors.push(format!("{path}: unknown key `{key}` (expected {})", known.join(", ")));
        return None;
    }
    let Some(value) = node.get(list) else {
        errors.push(format!("{path}: no `{list}` list"));
        return None;
    };
    items(value, path, list, errors)
}

/// The items of `value`, the value of `key` in `path`: a non-empty sequence of mappings, else `None` with the error
/// noted.
fn items<'a>(value: &'a Node, path: &str, key: &str, errors: &mut Vec<String>) -> Option<&'a [Node]> {
    let entries = match value {
        Node::Seq(entries) => entries.as_slice(),
        Node::Scalar(text) if text.is_empty() => &[],
        _ => {
            errors.push(format!("{path}: `{key}` is not a list"));
            return None;
        }
    };
    if entries.is_empty() {
        errors.push(format!("{path}: `{key}` is an empty list"));
        return None;
    }
    if let Some(index) = entries.iter().position(|entry| !matches!(entry, Node::Map(_))) {
        errors.push(format!("{path}: `{key}` item {} is not a mapping", index + 1));
        return None;
    }
    Some(entries)
}

/// A field's value as the report shows it.
fn shown(value: Option<i64>) -> String {
    value.map_or_else(|| "?".to_owned(), |value| value.to_string())
}

/// A file read and parsed, or its error noted.
fn parse(files: &dyn Files, path: &str, errors: &mut Vec<String>) -> Option<Node> {
    match files
        .read(path)
        .and_then(|text| yaml::parse(&text).map_err(|error| format!("{path}: {error}")))
    {
        Ok(node) => Some(node),
        Err(error) => {
            errors.push(error);
            None
        }
    }
}

/// The reference data's drops of a monster as written, for the comparison: (item, chance, amount).
type RawDrops = BTreeMap<u32, Vec<(i64, i64, i64)>>;

/// Each monster's drop list as the reference data writes it (item, chance, amount), for the comparison only.
fn monster_drops(files: &dyn Files, errors: &mut Vec<String>) -> RawDrops {
    let mut raw = RawDrops::new();
    let names = files.list(MONSTER_DEFINITIONS).unwrap_or_else(|error| {
        errors.push(error);
        Vec::new()
    });
    for name in names.iter().filter(|name| is_yaml(name)) {
        let path = format!("{MONSTER_DEFINITIONS}/{name}");
        let text = match files.read(&path) {
            Ok(text) => text,
            Err(error) => {
                errors.push(error);
                continue;
            }
        };
        // Only the monster's id and its `drops` block are read: the rest of the definition is the client's, imported
        // from the client's own files.
        let Some(node) = drops_section(&text, &path, errors) else {
            continue;
        };
        let Some(id) = node.get("id").and_then(Node::int).and_then(|id| u32::try_from(id).ok()) else {
            errors.push(format!("{path}: no id"));
            continue;
        };
        // A monster without drops has no `drops` key (most of them in the reference data); one written is a list.
        let drops = match node.get("drops") {
            None => &[][..],
            Some(value) => match items(value, &path, "drops", errors) {
                Some(drops) => drops,
                None => continue,
            },
        };
        let rows: Vec<(i64, i64, i64)> = drops
            .iter()
            .map(|drop| {
                let int = |key| drop.get(key).and_then(Node::int).unwrap_or(0);
                (int("item"), int("chance"), int("amount"))
            })
            // An empty slot (`{}`, an item of 0 or -1) drops nothing, as its loader reads it.
            .filter(|&(item, _, _)| item > 0)
            .collect();
        if !rows.is_empty() {
            raw.insert(id, rows);
        }
    }
    raw
}

/// The `id` line and the `drops` block of a monster definition, parsed: the reader does not need the rest.
fn drops_section(text: &str, path: &str, errors: &mut Vec<String>) -> Option<Node> {
    let mut section = String::new();
    let mut inside = false;
    for line in text.lines() {
        let top = !line.starts_with([' ', '-', '#']) && !line.trim().is_empty();
        if top {
            inside = line.starts_with("drops:");
            if line.starts_with("id:") {
                section.push_str(line);
                section.push('\n');
            }
        }
        if inside {
            section.push_str(line);
            section.push('\n');
        }
    }
    match yaml::parse(&section) {
        Ok(node) => Some(node),
        Err(error) => {
            errors.push(format!("{path}: {error}"));
            None
        }
    }
}

/// The map drops, numbered from 1 in file order; the maps the content lacks left out of each list (a drop with none
/// left is left out), and a drop whose item the content lacks.
fn map_drops(files: &dyn Files, content: &Content, notes: &mut Notes, errors: &mut Vec<String>) -> Vec<MapDropDoc> {
    let what = "map drops";
    let mut drops = Vec::new();
    let mut number = 0;
    let names = files.list(GLOBAL_DROPS).unwrap_or_else(|error| {
        errors.push(error);
        Vec::new()
    });
    for name in names.iter().filter(|name| is_yaml(name)) {
        let path = format!("{GLOBAL_DROPS}/{name}");
        let Some(node) = parse(files, &path, errors) else {
            continue;
        };
        let Some(entries) = shaped(&node, &path, &["drops"], "drops", errors) else {
            continue;
        };
        for entry in entries {
            number += 1;
            // Every drop of the reference data writes these four: one without is a broken source, refused.
            if let Some(key) = ["item_vnum", "chance", "quantity", "map_ids"]
                .into_iter()
                .find(|&key| entry.get(key).is_none())
            {
                errors.push(format!("{path}: drop {number} has no `{key}`"));
                continue;
            }
            let Some(listed_maps) = entry.get("map_ids").and_then(|maps| match maps {
                Node::Seq(maps) => Some(maps),
                _ => None,
            }) else {
                errors.push(format!("{path}: drop {number}: `map_ids` is not a list"));
                continue;
            };
            let int = |key: &str| entry.get(key).and_then(Node::int).unwrap_or(0);
            let (item, chance, amount) = (int("item_vnum"), int("chance"), int("quantity"));
            let row = format!("{name}: drop {number}, item {item}, chance {chance}");
            for key in ["races", "monster_vnums"] {
                if entry.get(key).is_some() {
                    notes.field(what, key);
                }
            }
            let mut maps = Vec::new();
            for listed in listed_maps {
                match listed.int().and_then(|map| u16::try_from(map).ok()) {
                    Some(map) if content.map(MapId::new(map)).is_some() => {
                        if !maps.contains(&map) {
                            maps.push(map);
                        }
                    }
                    _ => notes.leave(
                        "map drop maps",
                        LeftOut::NoMap,
                        format!("drop {number}: map {}", listed.text().unwrap_or("?")),
                    ),
                }
            }
            maps.sort_unstable();
            let item = u32::try_from(item)
                .ok()
                .filter(|&item| content.item(ItemVnum::new(item)).is_some());
            let chance = u32::try_from(chance)
                .ok()
                .filter(|chance| (1..=MAP_CHANCE_IN).contains(chance));
            let amount = u32::try_from(amount).ok().filter(|&amount| amount > 0);
            match (item, chance, amount) {
                _ if maps.is_empty() => notes.leave(what, LeftOut::NoMaps, row),
                (Some(item), Some(chance), Some(amount)) => drops.push(MapDropDoc {
                    id: number,
                    item,
                    chance,
                    amount,
                    maps,
                }),
                (None, _, _) => notes.leave(what, LeftOut::NoItem, row),
                (_, None, _) => notes.leave(what, LeftOut::Chance, row),
                (_, _, None) => notes.leave(what, LeftOut::Amount, row),
            }
        }
    }
    drops
}

/// The client's drop list of a monster: its whole `ITEM` row when the import kept it (`unknown.item`: 20 × item,
/// chance, amount; an item of 0 or -1 is empty), else its list in `drops/monsters/`.
fn client_slots(content: &Content, monster: u32) -> Vec<(i64, i64, i64)> {
    let vnum = MonsterVnum::new(monster);
    let kept = content
        .monster(vnum)
        .and_then(|def| def.unknown.iter().find(|(row, _)| &**row == "item"));
    if let Some((_, values)) = kept {
        return values
            .chunks(3)
            .filter_map(|slot| match *slot {
                [item, chance, amount] if item > 0 => Some((item, chance, amount)),
                _ => None,
            })
            .collect();
    }
    content.drops().get(vnum).map_or_else(Vec::new, |list| {
        list.drops
            .iter()
            .map(|drop| {
                (
                    i64::from(drop.item.get()),
                    i64::from(drop.chance),
                    i64::from(drop.amount),
                )
            })
            .collect()
    })
}

/// The comparison of the reference data's drop lists (as written) with the client's drop slots, for owner question 2:
/// monsters with a list in both, in one only, and equal; drops the same, in one only, with another chance or amount.
fn compare(raw: &RawDrops, content: &Content, report: &mut String) {
    let mut monsters: BTreeSet<u32> = raw.keys().copied().collect();
    monsters.extend(content.drops().iter().map(|list| list.monster.get()));
    monsters.extend(
        content
            .monsters()
            .iter()
            .filter(|monster| monster.unknown.iter().any(|(row, _)| &**row == "item"))
            .map(|monster| monster.id.get()),
    );
    let (mut both, mut only_reference, mut only_client, mut equal) = (0, 0, 0, 0);
    let (mut same, mut reference_drops, mut client_drops, mut chance, mut amount) = (0, 0, 0, 0, 0);
    let mut differing: Vec<String> = Vec::new();
    for monster in monsters {
        let reference = raw.get(&monster).cloned().unwrap_or_default();
        let mut client = client_slots(content, monster);
        match (reference.is_empty(), client.is_empty()) {
            (false, false) => both += 1,
            (false, true) => only_reference += 1,
            (true, false) => only_client += 1,
            (true, true) => continue,
        }
        if reference == client {
            equal += 1;
            same += reference.len();
            continue;
        }
        let mut notes = Vec::new();
        for (item, ref_chance, ref_amount) in reference {
            if let Some(index) = client.iter().position(|&slot| slot == (item, ref_chance, ref_amount)) {
                client.remove(index);
                same += 1;
            } else if let Some(index) = client.iter().position(|&(slot, _, _)| slot == item) {
                let (_, client_chance, client_amount) = client.remove(index);
                if client_chance != ref_chance {
                    chance += 1;
                    notes.push(format!("item {item} chance {ref_chance} (client {client_chance})"));
                }
                if client_amount != ref_amount {
                    amount += 1;
                    notes.push(format!("item {item} amount {ref_amount} (client {client_amount})"));
                }
            } else {
                reference_drops += 1;
                notes.push(format!("item {item} only in the reference"));
            }
        }
        for (item, _, _) in client {
            client_drops += 1;
            notes.push(format!("item {item} only in the client"));
        }
        differing.push(format!("monster {monster}: {}", notes.join(", ")));
    }
    let _ = writeln!(
        report,
        "the reference's monster drop lists against the client's (information: the client's are the content's): monsters with a list in both {both}, only the reference {only_reference}, \
         only the client {only_client}, equal lists {equal}; drops the same {same}, only in the reference \
         {reference_drops}, only in the client {client_drops}, another chance {chance}, another amount {amount}"
    );
    for line in differing {
        let _ = writeln!(report, "  {line}");
    }
}
