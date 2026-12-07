//! `importer game-data`: the client's items, buff cards, skills, monsters, BCard templates and texts into content
//! format 2 (`docs/spec/content/import.md`).
//!
//! The client's text archives are read from its `NostaleData` folder: `NSgtdData.NOS` (the data files),
//! `NSlangData_<LANG>.NOS` and `NScliData_<LANG>.NOS` (the texts of each language). Every row of every definition is
//! mapped to named fields; what no field holds is kept in `unknown.<row>` (`block`, `dat::Take`).

pub mod block;
pub mod card;
pub mod dialogs;
pub mod item;
pub mod monster;
pub mod skill;
pub mod slots;
pub mod templates;
pub mod texts;
pub mod write;

use crate::dat::{self, DataError, Notes};
use crate::text_archive::TextArchive;
use block::Block;
use content::{CardDoc, DropDoc, ItemDoc, Lang, MonsterDoc, MonsterDropsDoc, SkillDoc, TemplatesDoc};
use core::cell::RefCell;
use ids::TextTable;
use std::collections::{BTreeMap, BTreeSet};
use std::fmt;
use toml::Table;

/// The data archive.
pub const DATA_ARCHIVE: &str = "NSgtdData.NOS";

/// The keys of each document in the order they are written (a key not listed comes after, by name).
const ITEM_KEYS: &[&str] = &[
    "id",
    "name",
    "description",
    "icon",
    "price",
    "pocket",
    "kind",
    "sub_kind",
    "slot",
    "classes",
    "sex",
    "level",
    "job_level",
    "reputation_level",
    "heroic",
    "stack",
    "flags",
    "attack",
    "damage",
    "hit_rate",
    "crit",
    "upgrade",
    "defence",
    "resistances",
    "element",
    "cellons",
    "specialist",
    "shell",
    "heal",
    "usage",
    "duration",
    "uses",
    "morph",
    "color",
    "miniland",
    "effects",
    "unknown",
];
const CARD_KEYS: &[&str] = &[
    "id",
    "name",
    "description",
    "level",
    "group",
    "icon",
    "visual_effect",
    "duration",
    "disposition",
    "category",
    "element",
    "partner_level",
    "constant",
    "saved",
    "kept_on_death",
    "kept_on_specialist_change",
    "side_effects_delay",
    "on_expiry",
    "effects",
    "side_effects",
    "unknown",
];
const SKILL_KEYS: &[&str] = &[
    "id",
    "name",
    "description",
    "kind",
    "cast_id",
    "class",
    "attack",
    "element",
    "target",
    "hit",
    "affects",
    "range",
    "area",
    "cast_time",
    "cooldown",
    "mp_cost",
    "cp_cost",
    "price",
    "level",
    "class_levels",
    "secondary_weapon",
    "upgrade_of",
    "upgrade_type",
    "specialist_level",
    "passive_bonus",
    "dash_speed",
    "special_cost",
    "icon",
    "cast_effect",
    "cast_animation",
    "hit_effect",
    "hit_animation",
    "combos",
    "cells",
    "effects",
    "unknown",
];
const MONSTER_KEYS: &[&str] = &[
    "id",
    "name",
    "level",
    "race",
    "element",
    "resistances",
    "hp",
    "mp",
    "xp",
    "job_xp",
    "speed",
    "attack",
    "defence",
    "skills",
    "basic_effects",
    "card_effects",
    "mode_effects",
    "ai",
    "unknown",
];

/// The client files read, by name (the archives of `NostaleData`, as bytes).
pub trait Files {
    /// The bytes of a file of the folder (its name compared without ASCII case), or `None` when it is absent.
    ///
    /// # Errors
    ///
    /// A message when the file exists but cannot be read.
    fn read(&self, name: &str) -> Result<Option<Vec<u8>>, String>;
}

/// What an import made: every file to write (relative path, bytes) and its report.
#[derive(Debug, Default)]
pub struct Imported {
    /// The files, by relative path.
    pub files: BTreeMap<String, Vec<u8>>,
    /// What was imported and kept.
    pub report: Report,
}

/// The texts of one language: per table, how many; rows the client skips; trailing carriage returns dropped.
pub type LangReport = (Lang, Vec<(TextTable, usize)>, usize, usize);

/// What a kind's reader makes of a block: the ID, the document as a table, its effect slots, its `unknown` rows.
type Read = (u32, Table, usize, Vec<String>);

/// The counts of an import.
#[derive(Debug, Default)]
pub struct Report {
    /// Definitions per kind: items, cards, skills, monsters.
    pub definitions: [usize; 4],
    /// Effect slots per kind.
    pub slots: [usize; 4],
    /// Per kind, the rows kept in `unknown` and on how many definitions.
    pub unknown: [BTreeMap<String, usize>; 4],
    /// Per kind, why: the positions no field takes (`<row>[<position>]`), the rows not written exactly, the rows the
    /// mapping does not read (`<row> (row)`), each with its count of definitions.
    pub notes: [Notes; 4],
    /// The monsters' drop lists written: how many lists, how many drops.
    pub drops: (usize, usize),
    /// BCard templates written, and what was left out.
    pub templates: (usize, templates::Skipped),
    /// Per language: texts per table, rows the client skips, trailing carriage returns dropped.
    pub texts: Vec<LangReport>,
    /// The NPC dialogs (`npctalk.dat`, format 5).
    pub dialogs: dialogs::DialogReport,
    /// The language archives the client folder lacks (`NSlangData_<code>.NOS`, `NScliData_<code>.NOS`), each reported:
    /// the texts they would give are not written, and a re-import keeps the content's (council P4A).
    pub missing: Vec<String>,
}

const KINDS: [&str; 4] = ["items", "cards", "skills", "monsters"];

impl fmt::Display for Report {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (index, kind) in KINDS.iter().enumerate() {
            writeln!(
                f,
                "{kind}: {} definitions, {} effect slots",
                self.definitions[index], self.slots[index]
            )?;
            if !self.unknown[index].is_empty() {
                let rows: Vec<String> = self.unknown[index]
                    .iter()
                    .map(|(row, count)| format!("{row} {count}"))
                    .collect();
                writeln!(f, "  kept in unknown (row, definitions): {}", rows.join(", "))?;
                let notes: Vec<String> = self.notes[index]
                    .iter()
                    .map(|(why, count)| format!("{why} {count}"))
                    .collect();
                writeln!(f, "  why (position, definitions): {}", notes.join(", "))?;
            }
        }
        writeln!(
            f,
            "drop lists: {} monsters, {} drops (chance in {})",
            self.drops.0,
            self.drops.1,
            monster::DROP_CHANCE_IN
        )?;
        let (count, skipped) = self.templates;
        writeln!(
            f,
            "bcard templates: {count} (sub-types without a text {}, outside the table {}, negative text = text {})",
            skipped.without_text, skipped.outside, skipped.same_negative
        )?;
        writeln!(f, "{}", self.dialogs)?;
        for (lang, tables, skipped, trimmed) in &self.texts {
            let counts: Vec<String> = tables.iter().map(|(table, count)| format!("{table} {count}")).collect();
            writeln!(
                f,
                "texts {}: {}; rows the client skips {skipped}, trailing CR dropped {trimmed}",
                lang.code(),
                counts.join(", ")
            )?;
        }
        if !self.missing.is_empty() {
            writeln!(
                f,
                "missing archives (the content's texts they would give are kept): {}",
                self.missing.join(" ")
            )?;
        }
        Ok(())
    }
}

/// Imports the client's data and texts.
///
/// # Errors
///
/// Every problem found (a file that is missing or not an archive, a row that cannot be read): nothing is written then.
pub fn import(files: &dyn Files) -> Result<Imported, Vec<String>> {
    let mut imported = Imported::default();
    // The items read, for the monsters' drop slots; the drop lists, written after the monsters.
    let item_ids: RefCell<BTreeSet<u32>> = RefCell::default();
    let drop_lists: RefCell<BTreeMap<u32, Vec<DropDoc>>> = RefCell::default();
    // The specialist skills' card levels, by their order in the file.
    let specialist_levels: RefCell<skill::SpecialistLevels> = RefCell::default();
    let mut problems = Vec::new();
    let data = files
        .read(DATA_ARCHIVE)
        .and_then(|bytes| bytes.ok_or_else(|| "missing".to_owned()))
        .map_err(|error| vec![format!("{DATA_ARCHIVE}: {error}")])?;
    let archive = TextArchive::parse(&data).map_err(|error| vec![format!("{DATA_ARCHIVE}: {error}")])?;
    let record = |name: &str| -> Result<String, String> {
        let record = archive.find(name).ok_or_else(|| format!("{DATA_ARCHIVE}: no {name}"))?;
        let rows = record
            .rows()
            .map_err(|error| format!("{DATA_ARCHIVE}: {name}: {error}"))?;
        // The data files are ASCII; Latin-1 keeps any other byte as one character.
        Ok(rows.iter().map(|&byte| char::from(byte)).collect())
    };
    let mut kind = |index: usize,
                    name: &'static str,
                    array: &str,
                    order: &[&str],
                    header: &str,
                    read: &dyn Fn(Block<'_>, &mut Notes) -> Result<Read, DataError>| {
        let text = match record(name) {
            Ok(text) => text,
            Err(error) => {
                problems.push(error);
                return;
            }
        };
        let blocks = dat::blocks(&text, "VNUM");
        if blocks.is_empty() {
            problems.push(empty(name, array));
            return;
        }
        let mut files: BTreeMap<String, Vec<Table>> = BTreeMap::new();
        let mut ids = BTreeMap::new();
        for lines in blocks {
            let block = Block::new(name, lines);
            let line = block.line();
            match read(block, &mut imported.report.notes[index]) {
                Ok((id, table, slots, unknown)) => {
                    if let Some(first) = ids.insert(id, line) {
                        problems.push(format!("{name}:{line}: number {id} again (first at line {first})"));
                        continue;
                    }
                    imported.report.definitions[index] += 1;
                    imported.report.slots[index] += slots;
                    for row in unknown {
                        *imported.report.unknown[index].entry(row).or_default() += 1;
                    }
                    files.entry(write::thousands(id)).or_default().push(table);
                }
                Err(error) => problems.push(error.to_string()),
            }
        }
        for (thousands, mut tables) in files {
            tables.sort_by_key(|table| table.get("id").and_then(toml::Value::as_integer).unwrap_or(0));
            let path = format!("{array}s/{thousands}.toml");
            let body = write::tables(array, header, &tables, order);
            imported.files.insert(path, body.into_bytes());
        }
    };
    let header = |what: &str, file: &str| {
        format!(
            "{what} imported from the client's {file} by `importer game-data` (docs/spec/content/import.md).\nA \
             re-import rewrites this file."
        )
    };
    let table = |value: Result<Table, toml::ser::Error>| {
        value.map_err(|error| DataError {
            file: String::new(),
            line: 0,
            message: error.to_string(),
        })
    };
    kind(
        0,
        item::FILE,
        "item",
        ITEM_KEYS,
        &header("Items", item::FILE),
        &|block, notes| {
            let doc: ItemDoc = item::item(block, notes)?;
            item_ids.borrow_mut().insert(doc.id);
            Ok((
                doc.id,
                table(Table::try_from(&doc))?,
                doc.effects.len(),
                doc.unknown.keys().cloned().collect(),
            ))
        },
    );
    kind(
        1,
        card::FILE,
        "card",
        CARD_KEYS,
        &header("Buff cards", card::FILE),
        &|block, notes| {
            let doc: CardDoc = card::card(block, notes)?;
            let slots = doc.effects.len() + doc.side_effects.len();
            Ok((
                u32::from(doc.id),
                table(Table::try_from(&doc))?,
                slots,
                doc.unknown.keys().cloned().collect(),
            ))
        },
    );
    kind(
        2,
        skill::FILE,
        "skill",
        SKILL_KEYS,
        &header("Skills", skill::FILE),
        &|block, notes| {
            let mut doc: SkillDoc = skill::skill(block, notes)?;
            specialist_levels.borrow_mut().apply(&mut doc);
            Ok((
                u32::from(doc.id),
                table(Table::try_from(&doc))?,
                doc.effects.len(),
                doc.unknown.keys().cloned().collect(),
            ))
        },
    );
    kind(
        3,
        monster::FILE,
        "monster",
        MONSTER_KEYS,
        &header("Monsters and NPCs", monster::FILE),
        &|block, notes| {
            let known = |item: u32| item_ids.borrow().contains(&item);
            let (doc, drops): (MonsterDoc, _) = monster::monster(block, notes, &known)?;
            if !drops.is_empty() {
                drop_lists.borrow_mut().insert(doc.id, drops);
            }
            let slots = doc.basic_effects.len() + doc.card_effects.len() + doc.mode_effects.len();
            Ok((
                doc.id,
                table(Table::try_from(&doc))?,
                slots,
                doc.unknown.keys().cloned().collect(),
            ))
        },
    );
    let lists = drop_lists.into_inner();
    imported.report.drops = (lists.len(), lists.values().map(Vec::len).sum());
    let mut by_thousand: BTreeMap<String, Vec<Table>> = BTreeMap::new();
    for (id, drops) in lists {
        if let Ok(table) = Table::try_from(&MonsterDropsDoc { id, drops }) {
            by_thousand.entry(write::thousands(id)).or_default().push(table);
        }
    }
    for (thousands, tables) in by_thousand {
        let header = header("The monsters' drop lists (ITEM)", monster::FILE);
        let mut body = write::tables("monster", &header, &tables, &["id", "drops"]);
        let at = body.find("\n[[").unwrap_or(body.len());
        body.insert_str(at, &format!("chance_in = {}\n", monster::DROP_CHANCE_IN));
        let path = format!("{}/{thousands}.toml", content::MONSTER_DROPS_FOLDER);
        imported.files.insert(path, body.into_bytes());
    }
    match record(templates::FILE) {
        Ok(text) => {
            match template_blocks(&text)
                .and_then(|blocks| templates::templates(blocks).map_err(|error| error.to_string()))
            {
                Ok((bcard, skipped)) => {
                    imported.report.templates = (bcard.len(), skipped);
                    let doc = TemplatesDoc { bcard };
                    match Table::try_from(&doc)
                        .map_err(|error| error.to_string())
                        .and_then(|table| {
                            write::document(
                                &header("BCard templates", templates::FILE),
                                &table,
                                &[("bcard", &["id", "text", "negative", "format"])],
                            )
                        }) {
                        Ok(body) => {
                            imported
                                .files
                                .insert(content::TEMPLATES_FILE.to_owned(), body.into_bytes());
                        }
                        Err(error) => problems.push(error),
                    }
                }
                Err(error) => problems.push(error),
            }
        }
        Err(error) => problems.push(error),
    }
    let signs = record(dialogs::SIGNS_FILE).and_then(|text| dialogs::signs(&text));
    match record(dialogs::FILE)
        .and_then(|text| dialogs::dialogs(&text))
        .and_then(|(doc, report)| Ok((doc, report, signs?)))
    {
        Ok((mut doc, mut report, signs)) => {
            if signs.is_empty() {
                problems.push(format!(
                    "{DATA_ARCHIVE}: {}: no shop sign: a re-import would remove them all",
                    dialogs::SIGNS_FILE
                ));
            }
            report.signs = signs.len();
            doc.sign = signs;
            if doc.dialog.is_empty() {
                problems.push(format!(
                    "{DATA_ARCHIVE}: {}: no dialog: a re-import would remove them all",
                    dialogs::FILE
                ));
            }
            imported.report.dialogs = report;
            let header = header(
                "NPC dialogs: the server actions of each dialog's buttons; the shop signs' services (shoptype.dat)",
                dialogs::FILE,
            );
            imported.files.insert(
                content::DIALOGS_FILE.to_owned(),
                dialogs::document(&doc, &header).into_bytes(),
            );
        }
        Err(error) => problems.push(error),
    }
    for lang in Lang::ALL {
        let code = texts::file_code(lang);
        // Each archive on its own: one missing gives no texts of its tables, never fewer of the other's.
        let mut archive = |name: String| match files.read(&name) {
            Ok(Some(bytes)) => Some((name, bytes)),
            Ok(None) => {
                imported.report.missing.push(name);
                None
            }
            Err(error) => {
                problems.push(format!("{name}: {error}"));
                None
            }
        };
        let lang_archive = archive(format!("NSlangData_{code}.NOS"));
        let cli_archive = archive(format!("NScliData_{code}.NOS"));
        if lang_archive.is_none() && cli_archive.is_none() {
            continue;
        }
        let mut counts = Vec::new();
        let (mut skipped, mut trimmed) = (0, 0);
        let mut tables = Vec::new();
        if let Some((name, bytes)) = lang_archive {
            match TextArchive::parse(&bytes)
                .map_err(|error| error.to_string())
                .and_then(|archive| texts::language(&archive, lang))
            {
                Ok(read) => tables.extend(read),
                Err(error) => problems.push(format!("{name}: {error}")),
            }
        }
        if let Some((name, bytes)) = cli_archive {
            match TextArchive::parse(&bytes)
                .map_err(|error| error.to_string())
                .and_then(|archive| texts::constant_strings(&archive, lang))
            {
                Ok(table) => tables.push((TextTable::Client, table)),
                Err(error) => problems.push(format!("{name}: {error}")),
            }
        }
        for (table, texts) in tables {
            counts.push((table, texts.texts.len()));
            skipped += texts.skipped;
            trimmed += texts.trimmed;
            imported.files.insert(content::text_path(lang, table), texts.to_file());
        }
        imported.report.texts.push((lang, counts, skipped, trimmed));
    }
    if problems.is_empty() {
        Ok(imported)
    } else {
        Err(problems)
    }
}

/// The blocks of `BCard.dat`, or its problem when it has none.
fn template_blocks(text: &str) -> Result<Vec<Vec<dat::Line<'_>>>, String> {
    let blocks = dat::blocks(text, "VNUM");
    if blocks.is_empty() {
        return Err(empty(templates::FILE, "bcard"));
    }
    Ok(blocks)
}

/// The problem of a record without a definition: a re-import replaces its kind's folder (or `bcards.toml`) whole, so
/// an empty record would remove every definition of the kind (review of PR #11).
fn empty(record: &str, what: &str) -> String {
    format!("{DATA_ARCHIVE}: {record}: no {what} (no VNUM block): a re-import would remove them all")
}

/// The folders and files `importer game-data` owns in a content folder: a re-import replaces them whole. The text
/// files (`texts/<lang>/<table>.txt`) are replaced one by one, only those it writes: the texts of an archive the
/// client folder lacks stay as they are.
pub const OWNED: [&str; 7] = [
    content::ITEMS_FOLDER,
    content::CARDS_FOLDER,
    content::SKILLS_FOLDER,
    content::MONSTERS_FOLDER,
    content::MONSTER_DROPS_FOLDER,
    content::TEMPLATES_FILE,
    content::DIALOGS_FILE,
];
