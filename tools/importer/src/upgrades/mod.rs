//! `importer upgrades`: the reference server's configuration of shells, carved runes, cellons and tattoo designs into
//! `upgrades/*.toml` (decision D69: server-side data the client does not hold, converted once, then ours and edited
//! by hand; `docs/spec/content/import.md` §10).
//!
//! Read from its configuration folder (`systems/`): `shell_option_type_configuration.yaml` (each option's code, in its
//! `- id: <Name> # <code>` lines, and its ranges by grade), `shell_categories_config.yaml`,
//! `shell_level_effect_configuration.yaml`, `carve_rune/carve_rune_{weapon,armor}_bonus_configuration.yaml` and
//! `carve_rune/carve_rune_{weapon,armor}_upgrade_configuration.yaml`, `cellon_configuration.yaml`,
//! `tattoo/tattoo_books_configuration.yaml`.

pub mod yaml;

use crate::gamedata::write;
use content::{
    CellonOptionDoc, CellonsDoc, GradeRanges, RuneDoc, RuneLevelDoc, RuneLimits, RunesDoc, ShellCategoryDoc,
    ShellDrawDoc, ShellKind, ShellOptionDoc, ShellsDoc, TattooDoc, TattoosDoc,
};
use std::collections::BTreeMap;
use toml::Table;
use yaml::Node;

/// The files of the reference server's configuration folder, read by relative path.
pub trait Files {
    /// The text of a file (`carve_rune/...` relative to the folder).
    ///
    /// # Errors
    ///
    /// A message when the file is missing or cannot be read.
    fn read(&self, relative: &str) -> Result<String, String>;
}

/// The cast numbers of the client's skills, for the tattoo designs (`skills/` of the content folder).
pub type CastIds = BTreeMap<u16, u16>;

/// What a conversion made: the four files and what was left out.
#[derive(Debug, Default)]
pub struct Converted {
    /// The files, by relative path.
    pub files: BTreeMap<String, Vec<u8>>,
    /// What was left out or settled, one line each.
    pub notes: Vec<String>,
}

/// The client's constant string of each shell option code: weapon options 1–48 are keys 2827–2874, armour options
/// 51–92 keys 2875–2916, in code order (the owner's client, `NScliData`: each text names its option, "Enhanced
/// Damage: %s" for 1 and "Increased all elemental resistances" for 78).
#[must_use]
pub const fn shell_text(code: u8) -> Option<u32> {
    match code {
        1..=48 => Some(2826 + code as u32),
        51..=92 => Some(2824 + code as u32),
        _ => None,
    }
}

/// The cellon options of the reference configuration (its cellon type names, in code order) and the client's constant
/// string of each: the labels of the HP, MP and recovery increases (keys 484–487) and the two templates after the
/// cellon summary (2315, 2316).
const CELLONS: [(&str, u8, u32); 6] = [
    ("Hp", 0, 484),
    ("Mp", 1, 485),
    ("HpRecovery", 2, 486),
    ("MpRecovery", 3, 487),
    ("MpConsumption", 4, 2315),
    ("CriticalDamageDecrease", 5, 2316),
];

/// The rune powers' BCard types: weapons 105 and 106, armours 116 and 117 (reference server: its carved-rune types).
const WEAPON_POWERS: [i64; 2] = [105, 106];
const ARMOR_POWERS: [i64; 2] = [116, 117];

/// The chance of a shell line the reference server draws one time in two (`is_random`).
const RANDOM_LINE_CHANCE: u8 = 50;

/// Converts the configuration.
///
/// # Errors
///
/// Every problem found: nothing is written then.
pub fn convert(files: &dyn Files, casts: &CastIds) -> Result<Converted, Vec<String>> {
    let mut converted = Converted::default();
    let mut problems = Vec::new();
    let mut put = |path: &str, result: Result<(Table, Arrays), String>, header: &str| match result
        .and_then(|(table, arrays)| write::document(header, &table, arrays))
    {
        Ok(text) => {
            converted.files.insert(path.to_owned(), text.into_bytes());
        }
        Err(error) => problems.push(format!("{path}: {error}")),
    };
    let mut notes = Vec::new();
    let header = |what: &str| {
        format!(
            "{what}: server-side data converted once from the reference server's configuration by `importer upgrades`\n\
             (docs/spec/content/import.md §10; decision D69). Ours from then on: edit by hand."
        )
    };
    put(
        content::SHELLS_FILE,
        shells(files, &mut notes).and_then(|doc| {
            Table::try_from(&doc)
                .map_err(|error| error.to_string())
                .map(|table| (table, SHELL_ARRAYS))
        }),
        &header("Shell options, categories and draws"),
    );
    put(
        content::RUNES_FILE,
        runes(files, &mut notes).and_then(|doc| {
            Table::try_from(&doc)
                .map_err(|error| error.to_string())
                .map(|table| (table, RUNE_ARRAYS))
        }),
        &header("Carved runes"),
    );
    put(
        content::CELLONS_FILE,
        cellons(files).and_then(|doc| {
            Table::try_from(&doc)
                .map_err(|error| error.to_string())
                .map(|table| (table, CELLON_ARRAYS))
        }),
        &header("Cellon options"),
    );
    put(
        content::TATTOOS_FILE,
        tattoos(files, casts, &mut notes).and_then(|doc| {
            Table::try_from(&doc)
                .map_err(|error| error.to_string())
                .map(|table| (table, TATTOO_ARRAYS))
        }),
        &header("Tattoo designs"),
    );
    converted.notes = notes;
    if problems.is_empty() {
        Ok(converted)
    } else {
        Err(problems)
    }
}

/// The arrays of a one-document file and the order of each one's keys.
type Arrays = &'static [(&'static str, &'static [&'static str])];

const SHELL_ARRAYS: Arrays = &[
    ("option", &["id", "text", "ranges"]),
    ("category", &["name", "grade", "options", "weights"]),
    ("draw", &["shell", "armor", "rarity", "lines", "chances"]),
];
const RUNE_ARRAYS: Arrays = &[
    (
        "rune",
        &[
            "id",
            "armor",
            "power",
            "wand",
            "bcard",
            "first",
            "second",
            "scale",
            "second_scale",
            "cast",
            "weight",
        ],
    ),
    ("level", &["level", "power"]),
];
const CELLON_ARRAYS: Arrays = &[("option", &["id", "text", "from_level", "ranges"])];
const TATTOO_ARRAYS: Arrays = &[("tattoo", &["item", "cast", "skills"])];

fn read(files: &dyn Files, path: &str) -> Result<(String, Node), String> {
    let text = files.read(path)?;
    let node = yaml::parse(&text).map_err(|error| format!("{path}: {error}"))?;
    Ok((text, node))
}

fn int<T: TryFrom<i64>>(node: Option<&Node>, what: &str) -> Result<T, String> {
    node.and_then(Node::int)
        .and_then(|value| T::try_from(value).ok())
        .ok_or_else(|| format!("{what}: not a number in range"))
}

/// The shell file: options with their codes and ranges, categories, draws.
fn shells(files: &dyn Files, notes: &mut Vec<String>) -> Result<ShellsDoc, String> {
    let path = "shell_option_type_configuration.yaml";
    let (text, options) = read(files, path)?;
    // Each option's code is the comment of its `- id:` line.
    let mut codes: BTreeMap<String, u8> = BTreeMap::new();
    for line in text.lines() {
        let Some(rest) = line.trim_start_matches('\u{feff}').strip_prefix("- id:") else {
            continue;
        };
        let (name, code) = rest
            .split_once('#')
            .ok_or_else(|| format!("{path}: `{line}` has no code comment"))?;
        let code: u8 = code
            .trim()
            .parse()
            .map_err(|_| format!("{path}: `{line}`: the code is not a number"))?;
        codes.insert(name.trim().to_owned(), code);
    }
    let mut doc = ShellsDoc::default();
    for option in options.items() {
        let name = option.get("id").and_then(Node::text).unwrap_or_default();
        let code = *codes
            .get(name)
            .ok_or_else(|| format!("{path}: option {name} has no code"))?;
        let text = shell_text(code).ok_or_else(|| format!("{path}: option {name} ({code}) has no client text"))?;
        let range = |grade: &str| -> Result<Option<[i32; 2]>, String> {
            let values = option
                .get(&format!("{grade}_range_values"))
                .map(Node::items)
                .unwrap_or_default();
            match values {
                [] => Ok(None),
                [least, most] => Ok(Some([int(Some(least), name)?, int(Some(most), name)?])),
                _ => Err(format!(
                    "{path}: option {name}: {grade} range of {} values",
                    values.len()
                )),
            }
        };
        doc.option.push(ShellOptionDoc {
            id: code,
            text,
            ranges: GradeRanges {
                c: range("c")?,
                b: range("b")?,
                a: range("a")?,
                s: range("s")?,
                pvp: None,
            },
            upgrade_bonus: 0,
        });
    }
    doc.option.sort_by_key(|option| option.id);
    let by_name = |name: &str| {
        codes
            .get(name)
            .and_then(|code| doc.option.iter().find(|option| option.id == *code))
    };
    let (_, categories) = read(files, "shell_categories_config.yaml")?;
    let mut names: BTreeMap<String, String> = BTreeMap::new();
    for category in categories.items() {
        let reference = category.get("effect_category").and_then(Node::text).unwrap_or_default();
        let (grade, name) = category_name(reference).ok_or_else(|| format!("category `{reference}`"))?;
        let mut options = Vec::new();
        for option in category.get("possible_effects").map(Node::items).unwrap_or_default() {
            let option_name = option.text().unwrap_or_default();
            let Some(found) = by_name(option_name) else {
                return Err(format!("category {reference}: unknown option {option_name}"));
            };
            let ranges = found.ranges;
            let has = match grade {
                content::ShellGrade::C => ranges.c.is_some(),
                content::ShellGrade::B => ranges.b.is_some(),
                content::ShellGrade::A => ranges.a.is_some(),
                content::ShellGrade::S => ranges.s.is_some(),
                content::ShellGrade::Pvp => ranges.pvp.is_some(),
            };
            if has {
                options.push(found.id);
            } else {
                notes.push(format!(
                    "shells: {option_name} left out of {reference}: it has no range at that grade (never drawn there)"
                ));
            }
        }
        if options.is_empty() {
            notes.push(format!("shells: category {reference} left out: no option can be drawn"));
            continue;
        }
        names.insert(reference.to_ascii_lowercase(), name.clone());
        doc.category.push(ShellCategoryDoc {
            name,
            grade: Some(grade),
            options,
            weights: Vec::new(),
        });
    }
    let (_, levels) = read(files, "shell_level_effect_configuration.yaml")?;
    for shell in levels.items() {
        let reference = shell.get("shell_type").and_then(Node::text).unwrap_or_default();
        let (kind, armor) = shell_kind(reference).ok_or_else(|| format!("shell type `{reference}`"))?;
        for rarity in shell.get("rarities").map(Node::items).unwrap_or_default() {
            let level: i8 = int(rarity.get("rarity"), "rarity")?;
            let mut lines = Vec::new();
            let mut chances = Vec::new();
            for effect in rarity.get("possible_effects").map(Node::items).unwrap_or_default() {
                let category = effect.get("effect_category").and_then(Node::text).unwrap_or_default();
                let Some(name) = names.get(&category.to_ascii_lowercase()) else {
                    notes.push(format!(
                        "shells: a {category} line of {reference} rarity {level} left out (no such category)"
                    ));
                    continue;
                };
                lines.push(name.clone());
                let random = effect.get("is_random").and_then(Node::text) == Some("true");
                chances.push(if random { RANDOM_LINE_CHANCE } else { 100 });
            }
            if chances.iter().all(|&chance| chance == 100) {
                chances.clear();
            }
            doc.draw.push(ShellDrawDoc {
                shell: kind,
                armor,
                rarity: level,
                lines,
                chances,
            });
        }
    }
    Ok(doc)
}

/// A category's grade and our name: `CNormalWeapon` is grade C, `c_normal_weapon`; `BPvPWeapon` `b_pvp_weapon`.
fn category_name(reference: &str) -> Option<(content::ShellGrade, String)> {
    let mut chars = reference.chars();
    let grade = match chars.next()? {
        'C' => content::ShellGrade::C,
        'B' => content::ShellGrade::B,
        'A' => content::ShellGrade::A,
        'S' => content::ShellGrade::S,
        _ => return None,
    };
    let rest = chars.as_str().to_ascii_lowercase();
    let (kind, side) = rest
        .strip_suffix("weapon")
        .map(|kind| (kind, "weapon"))
        .or_else(|| rest.strip_suffix("armor").map(|kind| (kind, "armor")))?;
    let letter = reference.get(..1)?.to_ascii_lowercase();
    Some((grade, format!("{letter}_{kind}_{side}")))
}

/// A shell type's kind and side: `FullShellWeapon` is a full weapon shell.
fn shell_kind(reference: &str) -> Option<(ShellKind, bool)> {
    let (kind, side) = reference.split_once("Shell")?;
    let kind = match kind {
        "Half" => ShellKind::Half,
        "Full" => ShellKind::Full,
        "Special" => ShellKind::Special,
        "Pvp" => ShellKind::Pvp,
        "Perfect" => ShellKind::Perfect,
        _ => return None,
    };
    match side {
        "Weapon" => Some((kind, false)),
        "Armor" => Some((kind, true)),
        _ => None,
    }
}

/// The carved runes: each side's lines and powers, its limits, and the carving steps (every third a power).
fn runes(files: &dyn Files, notes: &mut Vec<String>) -> Result<RunesDoc, String> {
    let mut doc = RunesDoc::default();
    let mut id = 0u16;
    let mut steps = 0u8;
    for (side, armor, powers) in [("weapon", false, WEAPON_POWERS), ("armor", true, ARMOR_POWERS)] {
        let path = format!("carve_rune/carve_rune_{side}_bonus_configuration.yaml");
        let (_, bonus) = read(files, &path)?;
        let limits = RuneLimits {
            lines: int(bonus.get("max_bonus_count"), "max_bonus_count")?,
            powers: int(bonus.get("max_buff_count"), "max_buff_count")?,
        };
        if armor {
            doc.armor = limits;
        } else {
            doc.weapon = limits;
        }
        for effect in bonus.get("carve_rune_effects").map(Node::items).unwrap_or_default() {
            let kind: i64 = int(effect.get("bcard_type"), "bcard_type")?;
            let sub: i64 = int(effect.get("sub_type"), "sub_type")?;
            let power = powers.contains(&kind);
            let wand = match effect.get("exception_type").and_then(Node::int) {
                None | Some(0) => None,
                Some(1) => Some(false),
                Some(2) => Some(true),
                Some(other) => return Err(format!("{path}: exception type {other}")),
            };
            if effect.get("level_multiplier").is_some() {
                notes.push(format!(
                    "runes: {kind}.{} level_multiplier not converted (the damage per caster level is the client's text)",
                    sub + 1
                ));
            }
            let mut values: Vec<(i64, i32, i32)> = Vec::new();
            for value in effect.get("values").map(Node::items).unwrap_or_default() {
                values.push((
                    int(value.get("upgrade"), "upgrade")?,
                    int(value.get("value"), "value")?,
                    value
                        .get("secondary_value")
                        .map_or(Ok(0), |node| int(Some(node), "secondary_value"))?,
                ));
            }
            values.sort_by_key(|&(tier, _, _)| tier);
            if values
                .iter()
                .enumerate()
                .any(|(index, &(tier, _, _))| tier != index as i64 + 1)
            {
                return Err(format!("{path}: {kind}.{sub}: tiers are not 1, 2, 3, ..."));
            }
            // Powers: weapons store the line's tier as the chance and the card as the second value; armours the
            // secondary value as the chance (reference server: its rune generation).
            let (first, second): (Vec<i32>, Vec<i32>) = values
                .iter()
                .map(|&(tier, value, secondary)| match (power, armor) {
                    (true, false) => (i32::try_from(tier).unwrap_or(0), value),
                    (true, true) => (secondary, value),
                    (false, _) => (value, secondary),
                })
                .unzip();
            id += 1;
            doc.rune.push(RuneDoc {
                id,
                armor,
                bcard: format!("{kind}.{}", sub + 1),
                second: if second.iter().all(|&value| value == 0) {
                    Vec::new()
                } else {
                    second
                },
                first,
                scale: None,
                second_scale: None,
                cast: 0,
                power,
                wand,
                weight: 1,
            });
        }
        let upgrade = format!("carve_rune/carve_rune_{side}_upgrade_configuration.yaml");
        let (_, upgrades) = read(files, &upgrade)?;
        let count = u8::try_from(upgrades.get("upgrades").map(Node::items).unwrap_or_default().len())
            .map_err(|_| format!("{upgrade}: too many steps"))?;
        if steps != 0 && steps != count {
            return Err(format!("{upgrade}: {count} steps, the weapon's {steps}"));
        }
        steps = count;
    }
    // Each step draws one line; every third a power (reference server: its carving handlers).
    doc.level = (1..=steps)
        .map(|level| RuneLevelDoc {
            level,
            power: level % 3 == 0,
        })
        .collect();
    Ok(doc)
}

/// The cellon options: each option's range at each cellon level it appears in, from its first.
fn cellons(files: &dyn Files) -> Result<CellonsDoc, String> {
    let path = "cellon_configuration.yaml";
    let (_, config) = read(files, path)?;
    let mut ranges: BTreeMap<u8, (u8, Vec<[i32; 2]>)> = BTreeMap::new();
    let mut levels: Vec<&Node> = config
        .get("options")
        .map(Node::items)
        .unwrap_or_default()
        .iter()
        .collect();
    levels.sort_by_key(|level| level.get("cellon_level").and_then(Node::int).unwrap_or(0));
    for level in levels {
        let number: u8 = int(level.get("cellon_level"), "cellon_level")?;
        for option in level.get("options").map(Node::items).unwrap_or_default() {
            let name = option.get("type").and_then(Node::text).unwrap_or_default();
            let &(_, code, _) = CELLONS
                .iter()
                .find(|(known, _, _)| *known == name)
                .ok_or_else(|| format!("{path}: cellon type {name}"))?;
            let range = option.get("range");
            let least = int(range.and_then(|range| range.get("minimum")), "minimum")?;
            let most = int(range.and_then(|range| range.get("maximum")), "maximum")?;
            let (from, list) = ranges.entry(code).or_insert((number, Vec::new()));
            if usize::from(number - *from) != list.len() {
                return Err(format!("{path}: {name} skips a cellon level before {number}"));
            }
            list.push([least, most]);
        }
    }
    Ok(CellonsDoc {
        option: ranges
            .into_iter()
            .map(|(code, (from_level, ranges))| CellonOptionDoc {
                id: code,
                text: CELLONS
                    .iter()
                    .find(|(_, known, _)| *known == code)
                    .map_or(0, |&(_, _, text)| text),
                from_level,
                ranges,
            })
            .collect(),
        ..CellonsDoc::default()
    })
}

/// The tattoo designs: each pattern item and its skills; the cast number is the skills' (the client's `Skill.dat`).
fn tattoos(files: &dyn Files, casts: &CastIds, notes: &mut Vec<String>) -> Result<TattoosDoc, String> {
    let path = "tattoo/tattoo_books_configuration.yaml";
    let (_, books) = read(files, path)?;
    let mut doc = TattoosDoc::default();
    for book in books.items() {
        let item: u32 = int(book.get("book_vnum"), "book_vnum")?;
        let skills: Vec<u16> = book
            .get("skills")
            .map(Node::items)
            .unwrap_or_default()
            .iter()
            .map(|skill| int(Some(skill), "skills"))
            .collect::<Result<_, _>>()?;
        let mut cast_ids: Vec<u16> = skills.iter().filter_map(|skill| casts.get(skill).copied()).collect();
        cast_ids.sort_unstable();
        cast_ids.dedup();
        let cast = match cast_ids.as_slice() {
            [cast] => *cast,
            [] => {
                notes.push(format!("tattoos: design {item}: no skill in the content, cast 0"));
                0
            }
            [first, ..] => {
                notes.push(format!(
                    "tattoos: design {item}: its skills have casts {cast_ids:?}, the first kept"
                ));
                *first
            }
        };
        doc.tattoo.push(TattooDoc { item, cast, skills });
    }
    Ok(doc)
}
