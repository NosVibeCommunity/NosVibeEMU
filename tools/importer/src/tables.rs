//! `importer reference-data`, Phase 6: the reference data's specialist and companion lists into `specialists.toml` and
//! `companions.toml` (decision D125 of `docs/plan/phase-6.md`; `docs/spec/content/import.md` §17). Converted once (D69's
//! rule), then ours.
//!
//! The two files also hold tables that live in the reference server's code (timings, costs, experience tables, stats
//! formulas): those were written by hand once, as `progression.toml` (`import.md` §16), and are kept as they are in
//! the destination. This conversion replaces only the sections the reference data holds:
//!
//! | Reference file (`systems/`) | Becomes |
//! |---|---|
//! | `game_min_max_configuration.yaml` | `specialists.toml` `points.max_normal`, `points.max_additional`, `experience.max_level`; `companions.toml` `limits.max_level`, `limits.max_loyalty` |
//! | `sp_wing_info.yaml` | `specialists.toml` `[[wings]]` |
//! | `mates_buffs.yaml` | `companions.toml` `[[pet_buffs]]` |
//! | `sp_partner.yaml`, `partner_specialist_basic_configuration.yaml` | `companions.toml` `[[partner_card]]` (`buff`, `attack_effect`) |
//! | `partner_specialist_skill_roll_configuration.yaml` | `companions.toml` `partner_cards.ranks` chances (the scales are the code's, kept) |
//! | `game_revival_configuration.yaml` `mate_revival_configuration` | `companions.toml` `[revival]` savers, amounts and the delayed delay |
//!
//! A destination without the file is not written (its hand-written sections come first); a row naming a card, item
//! or monster the destination lacks is left out and listed.

use crate::upgrades::yaml::{self, Node};
use content::{CompanionsDoc, Content, PartnerCard, PetBuffs, SpecialistsDoc, Wings};
use ids::{CardId, ItemVnum, MonsterVnum};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The reference files this conversion reads, in `systems/`.
pub const FILES: [&str; 7] = [
    "systems/game_min_max_configuration.yaml",
    "systems/sp_wing_info.yaml",
    "systems/mates_buffs.yaml",
    "systems/sp_partner.yaml",
    "systems/partner_specialist_basic_configuration.yaml",
    "systems/partner_specialist_skill_roll_configuration.yaml",
    "systems/game_revival_configuration.yaml",
];

/// What the conversion made: the files and the report's lines.
#[derive(Debug, Default)]
pub struct Tables {
    /// The files, by relative path.
    pub files: BTreeMap<String, Vec<u8>>,
    /// The report.
    pub report: String,
}

/// Reads a whole reference file, or lists why not.
fn read(files: &dyn crate::reference::Files, path: &str, errors: &mut Vec<String>) -> Option<Node> {
    match files.read(path) {
        Ok(text) => match yaml::parse(&text) {
            Ok(node) => Some(node),
            Err(error) => {
                errors.push(format!("{path}: {error}"));
                None
            }
        },
        Err(error) => {
            errors.push(format!("{path}: {error}"));
            None
        }
    }
}

/// An integer key of a mapping, or an error naming it.
fn int(node: &Node, path: &str, key: &str, errors: &mut Vec<String>) -> Option<i64> {
    let value = node.get(key).and_then(Node::int);
    if value.is_none() {
        errors.push(format!("{path}: `{key}` is missing or not an integer"));
    }
    value
}

/// A number within a type's range, or an error naming it.
fn fit<T: TryFrom<i64>>(value: Option<i64>, path: &str, key: &str, errors: &mut Vec<String>) -> Option<T> {
    let value = value?;
    let fitted = T::try_from(value).ok();
    if fitted.is_none() {
        errors.push(format!("{path}: `{key}` = {value} is out of range"));
    }
    fitted
}

/// `hh:mm:ss` as milliseconds.
fn duration_ms(text: &str) -> Option<u32> {
    let mut parts = text.split(':').map(|part| part.trim().parse::<u32>().ok());
    let (hours, minutes, seconds) = (parts.next()??, parts.next()??, parts.next()??);
    if parts.next().is_some() || minutes >= 60 || seconds >= 60 {
        return None;
    }
    hours
        .checked_mul(3600)?
        .checked_add(minutes * 60 + seconds)?
        .checked_mul(1000)
}

/// What a conversion leaves out, by list.
#[derive(Default)]
struct LeftOut(BTreeMap<&'static str, Vec<String>>);

impl LeftOut {
    fn add(&mut self, what: &'static str, row: String) {
        self.0.entry(what).or_default().push(row);
    }
}

/// Converts the reference data's lists into the destination's two tables.
///
/// # Errors
///
/// Every reference file that is missing, cannot be read or lacks a key, one line each.
pub fn convert(files: &dyn crate::reference::Files, content: &Content) -> Result<Tables, Vec<String>> {
    let mut errors = Vec::new();
    let nodes: Vec<Option<Node>> = FILES.iter().map(|path| read(files, path, &mut errors)).collect();
    if !errors.is_empty() {
        return Err(errors);
    }
    let node = |at: usize| nodes[at].as_ref().unwrap_or(&Node::Seq(Vec::new())).clone();
    let (limits, wings, pets, partner, basic, ranks, revival) =
        (node(0), node(1), node(2), node(3), node(4), node(5), node(6));
    let mut left = LeftOut::default();
    let mut tables = Tables::default();
    let mut report = String::new();
    let mut not_converted: BTreeMap<String, u32> = BTreeMap::new();

    // specialists.toml
    let path = FILES[0];
    let max_normal: Option<u32> = fit(
        int(&limits, path, "max_sp_base_points", &mut errors),
        path,
        "max_sp_base_points",
        &mut errors,
    );
    let max_additional: Option<u32> = fit(
        int(&limits, path, "max_sp_additional_points", &mut errors),
        path,
        "max_sp_additional_points",
        &mut errors,
    );
    let max_card_level: Option<u8> = fit(
        int(&limits, path, "max_sp_level", &mut errors),
        path,
        "max_sp_level",
        &mut errors,
    );
    let max_mate_level: Option<u8> = fit(
        int(&limits, path, "max_mate_level", &mut errors),
        path,
        "max_mate_level",
        &mut errors,
    );
    let max_loyalty: Option<u16> = fit(
        int(&limits, path, "max_mate_loyalty", &mut errors),
        path,
        "max_mate_loyalty",
        &mut errors,
    );
    let wing_rows = wing_rows(&wings, content, &mut left, &mut not_converted, &mut errors);
    let pet_rows = pet_rows(&pets, content, &mut left, &mut errors);
    let card_rows = partner_card_rows(&partner, &basic, content, &mut left, &mut not_converted, &mut errors);
    let rank_rows = rank_rows(&ranks, &mut errors);
    let revival = revival
        .get("mate_revival_configuration")
        .cloned()
        .unwrap_or(Node::Map(Vec::new()));
    let revival_values = revival_values(&revival, content, &mut left, &mut not_converted, &mut errors);
    if !errors.is_empty() {
        return Err(errors);
    }

    if content.specialists().is_present() {
        let mut doc: SpecialistsDoc = content.specialists().doc().clone();
        doc.points.max_normal = max_normal.unwrap_or(doc.points.max_normal);
        doc.points.max_additional = max_additional.unwrap_or(doc.points.max_additional);
        doc.experience.max_level = max_card_level.unwrap_or(doc.experience.max_level);
        doc.wings = wing_rows;
        crate::economy::cards(files, content, &mut doc, &mut report, &mut errors);
        let _ = writeln!(
            report,
            "specialists: pools {} and {}, card level {}, {} wings designs",
            doc.points.max_normal,
            doc.points.max_additional,
            doc.experience.max_level,
            doc.wings.len()
        );
        match write(SPECIALISTS_HEADER, toml::to_string(&doc)) {
            Ok(text) => {
                tables
                    .files
                    .insert(content::SPECIALISTS_FILE.to_owned(), text.into_bytes());
            }
            Err(error) => errors.push(format!("{}: {error}", content::SPECIALISTS_FILE)),
        }
    } else {
        let _ = writeln!(
            report,
            "specialists.toml: not written, the destination has none (its hand-written sections come first: \
             docs/spec/content/import.md §17)"
        );
    }

    if content.companions().is_present() {
        let mut doc: CompanionsDoc = content.companions().doc().clone();
        doc.limits.max_level = max_mate_level.unwrap_or(doc.limits.max_level);
        doc.limits.max_loyalty = max_loyalty.unwrap_or(doc.limits.max_loyalty);
        for (rank, chance) in &rank_rows {
            match doc.partner_cards.ranks.iter_mut().find(|row| row.rank == *rank) {
                Some(row) => row.chance = *chance,
                None => errors.push(format!(
                    "{}: rank {rank} has no row in the destination's companions.toml (its scale is written by hand)",
                    FILES[5]
                )),
            }
        }
        if let Some(values) = revival_values {
            let revival = &mut doc.revival;
            revival.pet_savers = values.pet_savers;
            revival.partner_savers = values.partner_savers;
            revival.saver_amount = values.saver_amount;
            revival.delayed_saver = values.delayed_saver;
            revival.delayed_saver_amount = values.delayed_saver_amount;
            revival.delayed_delay_ms = values.delayed_delay_ms;
        }
        doc.partner_card = card_rows;
        doc.pet_buffs = pet_rows;
        let _ = writeln!(
            report,
            "companions: level {}, loyalty {}, {} ranks, {} partner cards, {} pets with buffs, savers {:?} and {:?}",
            doc.limits.max_level,
            doc.limits.max_loyalty,
            rank_rows.len(),
            doc.partner_card.len(),
            doc.pet_buffs.len(),
            doc.revival.pet_savers,
            doc.revival.partner_savers
        );
        match write(COMPANIONS_HEADER, toml::to_string(&doc)) {
            Ok(text) => {
                tables
                    .files
                    .insert(content::COMPANIONS_FILE.to_owned(), text.into_bytes());
            }
            Err(error) => errors.push(format!("{}: {error}", content::COMPANIONS_FILE)),
        }
    } else {
        let _ = writeln!(
            report,
            "companions.toml: not written, the destination has none (its hand-written sections come first: \
             docs/spec/content/import.md §17)"
        );
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    for (what, rows) in &left.0 {
        let _ = writeln!(report, "left out, {what} ({})", rows.len());
        for row in rows {
            let _ = writeln!(report, "  {row}");
        }
    }
    for (key, count) in &not_converted {
        let _ = writeln!(report, "not converted: {key} ({count})");
    }
    tables.report = report;
    Ok(tables)
}

const SPECIALISTS_HEADER: &str = "The specialist cards' rules and tables (docs/spec/content/format.md §2, D125 of \
docs/plan/phase-6.md).\nWritten by hand once from the reference server's code ([transform], [points] but the \
pools, [free_points], [costs],\n[effects], [bonuses], [experience] but max_level: docs/spec/content/import.md §17); \
the pools, the card level\nand [[wings]] converted once from its data by `importer reference-data`. Ours from then on.";

const COMPANIONS_HEADER: &str = "The partners' and pets' rules and tables (docs/spec/content/format.md §2, D125 of \
docs/plan/phase-6.md).\nWritten by hand once from the reference server's code ([[stats]], [experience], \
[regeneration], [partner_gear],\n[partner_cards] but the rank chances, the revival's delays and percents: \
docs/spec/content/import.md §17); the\nlimits, the rank chances, the savers, [[partner_card]] and [[pet_buffs]] \
converted once from its data by\n`importer reference-data`. Ours from then on.";

/// The document as TOML with its header comment, written compactly: a section per table, a list of rows one inline
/// row per line, `[[array]]` blocks for the top-level lists, nested values inline.
pub(crate) fn write(header: &str, body: Result<String, toml::ser::Error>) -> Result<String, String> {
    let body = body.map_err(|error| error.to_string())?;
    let table: toml::Table = body.parse().map_err(|error: toml::de::Error| error.to_string())?;
    let mut out = String::new();
    for line in header.lines() {
        out.push_str("# ");
        out.push_str(line);
        out.push('\n');
    }
    // Plain keys first, then sections, then the top-level lists of rows.
    let rows = |value: &toml::Value| {
        value
            .as_array()
            .is_some_and(|items| !items.is_empty() && items.iter().all(toml::Value::is_table))
    };
    let plain: Vec<_> = table
        .iter()
        .filter(|(_, value)| !value.is_table() && !rows(value))
        .collect();
    if !plain.is_empty() {
        out.push('\n');
        for (key, value) in plain {
            entry(&mut out, key, value);
        }
    }
    for (key, value) in &table {
        if let Some(section) = value.as_table() {
            out.push_str(&format!("\n[{key}]\n"));
            for (key, value) in section {
                entry(&mut out, key, value);
            }
        }
    }
    for (key, value) in &table {
        if rows(value) {
            for row in value.as_array().into_iter().flatten() {
                out.push_str(&format!("\n[[{key}]]\n"));
                for (key, value) in row.as_table().into_iter().flatten() {
                    entry(&mut out, key, value);
                }
            }
        }
    }
    Ok(out)
}

/// One `key = value` line: a list of rows or a long list over several lines, anything else inline.
fn entry(out: &mut String, key: &str, value: &toml::Value) {
    let inline = value.to_string();
    match value.as_array() {
        Some(items) if !items.is_empty() && (items.iter().all(toml::Value::is_table) || inline.len() > 100) => {
            out.push_str(&format!("{key} = [\n"));
            let per_line = if items.iter().all(toml::Value::is_table) { 1 } else { 10 };
            for chunk in items.chunks(per_line) {
                let line: Vec<String> = chunk.iter().map(ToString::to_string).collect();
                out.push_str(&format!("    {},\n", line.join(", ")));
            }
            out.push_str("]\n");
        }
        _ => out.push_str(&format!("{key} = {inline}\n")),
    }
}

/// `sp_wing_info.yaml`: design → buffs. Cards the destination lacks are left out; a design left with none too.
fn wing_rows(
    node: &Node,
    content: &Content,
    left: &mut LeftOut,
    not_converted: &mut BTreeMap<String, u32>,
    errors: &mut Vec<String>,
) -> Vec<Wings> {
    let path = FILES[1];
    let Node::Map(entries) = node else {
        errors.push(format!("{path}: not a mapping of designs"));
        return Vec::new();
    };
    let mut rows = Vec::new();
    for (key, entry) in entries {
        let Ok(design) = key.parse::<u8>() else {
            errors.push(format!("{path}: design `{key}` is not a number 0-255"));
            continue;
        };
        let mut cards = Vec::new();
        for buff in entry.get("buffs").map(Node::items).unwrap_or_default() {
            let Some(card) = buff
                .get("buff_id")
                .and_then(Node::int)
                .and_then(|id| u16::try_from(id).ok())
            else {
                errors.push(format!("{path}: design {design}: a buff without a `buff_id`"));
                continue;
            };
            if buff.get("is_permanent").and_then(Node::text) != Some("true") {
                *not_converted
                    .entry("wings buffs that are not permanent".to_owned())
                    .or_default() += 1;
            }
            if content.card(CardId::new(card)).is_some() {
                cards.push(card);
            } else {
                left.add("wings cards the content lacks", format!("design {design}: card {card}"));
            }
        }
        if cards.is_empty() {
            left.add("wings designs without a card", format!("design {design}"));
        } else {
            rows.push(Wings { design, cards });
        }
    }
    rows.sort_by_key(|row| row.design);
    rows
}

/// `mates_buffs.yaml`: pet → buffs.
fn pet_rows(node: &Node, content: &Content, left: &mut LeftOut, errors: &mut Vec<String>) -> Vec<PetBuffs> {
    let path = FILES[2];
    let mut rows: Vec<PetBuffs> = Vec::new();
    for entry in node.items() {
        let Some(pet) = entry
            .get("pet_vnum")
            .and_then(Node::int)
            .and_then(|id| u32::try_from(id).ok())
        else {
            errors.push(format!("{path}: a row without a `pet_vnum`"));
            continue;
        };
        if content.monster(MonsterVnum::new(pet)).is_none() {
            left.add("pets the content lacks", format!("pet {pet}"));
            continue;
        }
        let mut cards = Vec::new();
        for buff in entry.get("buff_ids").map(Node::items).unwrap_or_default() {
            match buff.int().and_then(|id| u16::try_from(id).ok()) {
                Some(card) if content.card(CardId::new(card)).is_some() => cards.push(card),
                Some(card) => left.add("pet buff cards the content lacks", format!("pet {pet}: card {card}")),
                None => errors.push(format!("{path}: pet {pet}: a buff that is not a card number")),
            }
        }
        if cards.is_empty() {
            left.add("pets without a buff", format!("pet {pet}"));
        } else if rows.iter().any(|row| row.pet == pet) {
            left.add("pets listed twice (the first kept)", format!("pet {pet}"));
        } else {
            rows.push(PetBuffs { pet, cards });
        }
    }
    rows.sort_by_key(|row| row.pet);
    rows
}

/// `sp_partner.yaml` (owner buffs) and `partner_specialist_basic_configuration.yaml` (basic attacks' effects), merged by
/// morph; a morph with neither is not written.
fn partner_card_rows(
    partner: &Node,
    basic: &Node,
    content: &Content,
    left: &mut LeftOut,
    not_converted: &mut BTreeMap<String, u32>,
    errors: &mut Vec<String>,
) -> Vec<PartnerCard> {
    let mut rows: BTreeMap<u16, PartnerCard> = BTreeMap::new();
    for (path, node, key) in [(FILES[3], partner, "buff_id"), (FILES[4], basic, "attack")] {
        for entry in node.items() {
            let Some(morph) = entry
                .get("morph_id")
                .and_then(Node::int)
                .and_then(|id| u16::try_from(id).ok())
            else {
                errors.push(format!("{path}: a row without a `morph_id`"));
                continue;
            };
            if entry.get("name").is_some() {
                *not_converted.entry(format!("{path}: name")).or_default() += 1;
            }
            let Some(value) = entry.get(key) else {
                continue;
            };
            let Some(value) = value.int().and_then(|id| u16::try_from(id).ok()) else {
                errors.push(format!("{path}: morph {morph}: `{key}` is not a number"));
                continue;
            };
            let row = rows.entry(morph).or_insert(PartnerCard {
                morph,
                ..PartnerCard::default()
            });
            if key == "buff_id" {
                if content.card(CardId::new(value)).is_some() {
                    row.buff = Some(value);
                } else {
                    left.add(
                        "partner card buffs the content lacks",
                        format!("morph {morph}: card {value}"),
                    );
                }
            } else {
                row.attack_effect = Some(value);
            }
        }
    }
    rows.into_values()
        .filter(|row| row.buff.is_some() || row.attack_effect.is_some())
        .collect()
}

/// `partner_specialist_skill_roll_configuration.yaml`: rank → chance.
fn rank_rows(node: &Node, errors: &mut Vec<String>) -> Vec<(u8, u16)> {
    let path = FILES[5];
    let mut rows = Vec::new();
    for entry in node.items() {
        let rank = fit::<u8>(int(entry, path, "skill_rank", errors), path, "skill_rank", errors);
        let chance = fit::<u16>(int(entry, path, "chance", errors), path, "chance", errors);
        if let (Some(rank), Some(chance)) = (rank, chance) {
            rows.push((rank, chance));
        }
    }
    rows
}

/// The revival values the reference data holds.
struct RevivalValues {
    pet_savers: Vec<u32>,
    partner_savers: Vec<u32>,
    saver_amount: u16,
    delayed_saver: u32,
    delayed_saver_amount: u16,
    delayed_delay_ms: u32,
}

/// `game_revival_configuration.yaml` `mate_revival_configuration`. Savers the destination lacks are left out.
fn revival_values(
    node: &Node,
    content: &Content,
    left: &mut LeftOut,
    not_converted: &mut BTreeMap<String, u32>,
    errors: &mut Vec<String>,
) -> Option<RevivalValues> {
    let path = FILES[6];
    let mut savers = |key: &str| -> Vec<u32> {
        let mut items = Vec::new();
        for item in node.get(key).map(Node::items).unwrap_or_default() {
            match item.int().and_then(|id| u32::try_from(id).ok()) {
                Some(id) if content.item(ItemVnum::new(id)).is_some() => items.push(id),
                Some(id) => left.add("savers the content lacks", format!("{key}: item {id}")),
                None => errors.push(format!("{path}: `{key}` holds a value that is not an item number")),
            }
        }
        items
    };
    let pet_savers = savers("mate_instant_revival_penalization_saver");
    let partner_savers = savers("partner_instant_revival_penalization_saver");
    let pet_amount: Option<u16> = fit(
        int(node, path, "mate_instant_revival_penalization_saver_amount", errors),
        path,
        "mate_instant_revival_penalization_saver_amount",
        errors,
    );
    let partner_amount: Option<u16> = fit(
        int(node, path, "partner_instant_revival_penalization_saver_amount", errors),
        path,
        "partner_instant_revival_penalization_saver_amount",
        errors,
    );
    let delayed_saver: Option<u32> = fit(
        int(node, path, "delayed_revival_penalization_saver", errors),
        path,
        "delayed_revival_penalization_saver",
        errors,
    );
    let delayed_saver_amount: Option<u16> = fit(
        int(node, path, "delayed_revival_penalization_saver_amount", errors),
        path,
        "delayed_revival_penalization_saver_amount",
        errors,
    );
    let delayed_delay_ms = node
        .get("delayed_revival_delay")
        .and_then(Node::text)
        .and_then(duration_ms);
    if delayed_delay_ms.is_none() {
        errors.push(format!("{path}: `delayed_revival_delay` is missing or not hh:mm:ss"));
    }
    for key in [
        "loyalty_death_penalization_amount",
        "no_loyalty_death_penalization_min_authority",
    ] {
        if node.get(key).is_some() {
            *not_converted.entry(format!("{path}: {key}")).or_default() += 1;
        }
    }
    if pet_amount != partner_amount {
        errors.push(format!(
            "{path}: the pets' and the partners' instant saver amounts differ ({pet_amount:?}, {partner_amount:?}): \
             companions.toml has one"
        ));
    }
    let delayed_saver = delayed_saver?;
    if content.item(ItemVnum::new(delayed_saver)).is_none() {
        errors.push(format!(
            "{path}: the delayed saver {delayed_saver} is not an item of the content"
        ));
    }
    Some(RevivalValues {
        pet_savers,
        partner_savers,
        saver_amount: pet_amount?,
        delayed_saver,
        delayed_saver_amount: delayed_saver_amount?,
        delayed_delay_ms: delayed_delay_ms?,
    })
}

#[cfg(test)]
mod tests {
    use super::duration_ms;

    #[test]
    fn durations_are_hours_minutes_seconds() {
        assert_eq!(duration_ms("00:03:00"), Some(180_000));
        assert_eq!(duration_ms("01:00:02"), Some(3_602_000));
        assert_eq!(duration_ms("00:60:00"), None);
        assert_eq!(duration_ms("3:00"), None);
    }
}
