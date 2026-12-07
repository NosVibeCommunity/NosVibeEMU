//! `importer social-data`, Phase 8: the reference data's family and NosBazaar configuration into `families.toml` and
//! `bazaar.toml` (decision D168 of `docs/plan/phase-8.md`; `docs/spec/content/import.md` §19). Converted once (D69's
//! rule), then ours.
//!
//! The two files also hold what the reference data does not (the texts' lengths, the histories, the FXP awards, the
//! faction eggs; the fee formulas, the medals, the category tree, the specialist cards and storage choices): those are
//! the destination's when it has the file, else the official values ([`FamilyRulesDoc::default`],
//! [`BazaarRulesDoc::default`]). This conversion replaces only the values the reference data holds:
//!
//! | Reference file (`systems/`) | Becomes |
//! |---|---|
//! | `family_configuration.yaml` | `families.toml` `[create]` (fee, party size, name lengths), `members.max_deputies`, `members.rejoin_cooldown_hours`, `experience.levels`, `[[upgrade]]` |
//! | `bazaar_configuration.yaml` | `bazaar.toml` `page_size`, `request_throttle_ms`, `list_throttle_ms`, `without_medal.max_listings` |
//!
//! Left as they are, and listed: `creation_is_group_required` (false there; the client's texts require a party),
//! `keeper_limit`, `default_membership_capacity` (the reference stores it and never reads it as the limit: 50 is),
//! `maximum_listed_items_medal` (90 there; the client's text 11840 says 100).

use crate::reference::Files;
use crate::upgrades::yaml::{self, Node};
use content::{BazaarRulesDoc, Content, FamilyRulesDoc, FamilyUpgrade, FamilyUpgradeKind};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// The reference family configuration.
pub const FAMILY_CONFIGURATION: &str = "systems/family_configuration.yaml";
/// The reference NosBazaar configuration.
pub const BAZAAR_CONFIGURATION: &str = "systems/bazaar_configuration.yaml";

/// What a conversion made: the two files and the report.
#[derive(Debug, Default)]
pub struct Converted {
    /// The files, by relative path.
    pub files: BTreeMap<String, Vec<u8>>,
    /// The report.
    pub report: String,
}

/// The reference's upgrade type names (`FamilyUpgradeType`), as the client's codes.
const UPGRADE_TYPES: [(&str, FamilyUpgradeKind); 6] = [
    ("INCREASE_ATTACK_DEFENSE", FamilyUpgradeKind::AttackDefence),
    ("INCREASE_FOOD_SNACK_REGEN", FamilyUpgradeKind::Food),
    ("DECREASE_SHIP_TP_COST", FamilyUpgradeKind::Teleport),
    ("INCREASE_POTION_REGEN", FamilyUpgradeKind::Potion),
    ("INCREASE_FAMILY_WAREHOUSE", FamilyUpgradeKind::Warehouse),
    ("INCREASE_FAMILY_MEMBERS_LIMIT", FamilyUpgradeKind::Members),
];

const FAMILIES_HEADER: &str = "The family rules (docs/spec/content/format.md §2, D163 and D168 of docs/plan/phase-8.md).\n\
The founding, the deputies, the rejoin cooldown, the FXP levels and the upgrades' values converted once from the\n\
reference data by `importer social-data` (docs/spec/content/import.md §19); the rest written by hand from the\n\
reference servers' code and the client's texts. Ours from then on.";

const BAZAAR_HEADER: &str = "The NosBazaar rules (docs/spec/content/format.md §2, D167 and D168 of docs/plan/phase-8.md).\n\
The page size, the throttles and the listings without a medal converted once from the reference data by\n\
`importer social-data` (docs/spec/content/import.md §19); the fees (the client's own computation), the medals, the\n\
categories and the rest written by hand from the client's texts and the reference servers' code. Ours from then on.";

/// Reads a whole reference file, or lists why not.
fn read(files: &dyn Files, path: &str, errors: &mut Vec<String>) -> Option<Node> {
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

/// An integer key within a type's range, or an error naming it.
fn int<T: TryFrom<i64>>(node: &Node, path: &str, key: &str, errors: &mut Vec<String>) -> Option<T> {
    let value = node.get(key).and_then(Node::int);
    let fitted = value.and_then(|value| T::try_from(value).ok());
    if fitted.is_none() {
        errors.push(format!("{path}: `{key}` is missing, not an integer or out of range"));
    }
    fitted
}

/// A .NET time span `d.hh:mm:ss` (or `hh:mm:ss`) as whole hours; none with minutes or seconds.
fn span_hours(text: &str) -> Option<u16> {
    let (days, clock) = text.split_once('.').unwrap_or(("0", text));
    let mut parts = clock.split(':').map(|part| part.trim().parse::<u32>().ok());
    let (hours, minutes, seconds) = (parts.next()??, parts.next()??, parts.next()??);
    if parts.next().is_some() || minutes != 0 || seconds != 0 || hours >= 24 {
        return None;
    }
    let days: u32 = days.trim().parse().ok()?;
    u16::try_from(days.checked_mul(24)?.checked_add(hours)?).ok()
}

/// Converts the reference data's two configurations against the destination `content`.
///
/// # Errors
///
/// Every reference file that is missing, cannot be read or lacks a key, one line each: nothing is written then.
pub fn convert(files: &dyn Files, content: &Content) -> Result<Converted, Vec<String>> {
    let mut errors = Vec::new();
    let family = read(files, FAMILY_CONFIGURATION, &mut errors);
    let bazaar = read(files, BAZAAR_CONFIGURATION, &mut errors);
    let (Some(family), Some(bazaar)) = (family, bazaar) else {
        return Err(errors);
    };
    let mut report = String::new();
    let families = families(&family, content, &mut report, &mut errors);
    let bazaar = bazaar_rules(&bazaar, content, &mut report, &mut errors);
    if !errors.is_empty() {
        return Err(errors);
    }
    let mut converted = Converted::default();
    for (path, header, body) in [
        (content::FAMILIES_FILE, FAMILIES_HEADER, toml::to_string(&families)),
        (content::BAZAAR_FILE, BAZAAR_HEADER, toml::to_string(&bazaar)),
    ] {
        match crate::tables::write(header, body) {
            Ok(text) => {
                converted.files.insert(path.to_owned(), text.into_bytes());
            }
            Err(error) => errors.push(format!("{path}: {error}")),
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    converted.report = report;
    Ok(converted)
}

/// `families.toml`: the destination's (else the official values) with the reference's founding, deputies, cooldown,
/// levels and upgrade values.
fn families(node: &Node, content: &Content, report: &mut String, errors: &mut Vec<String>) -> FamilyRulesDoc {
    let path = FAMILY_CONFIGURATION;
    let mut doc = if content.family_rules().is_present() {
        content.family_rules().doc().clone()
    } else {
        FamilyRulesDoc::default()
    };
    if let Some(fee) = int(node, path, "creation_price", errors) {
        doc.create.fee = fee;
    }
    if let Some(size) = int(node, path, "creation_group_members_required", errors) {
        doc.create.party_size = size;
    }
    if let Some(least) = int(node, path, "minimum_name_length", errors) {
        doc.create.name_min_chars = least;
    }
    if let Some(most) = int(node, path, "maximum_name_length", errors) {
        doc.create.name_max_chars = most;
    }
    if let Some(deputies) = int(node, path, "deputy_limit", errors) {
        doc.members.max_deputies = deputies;
    }
    match node
        .get("time_between_family_rejoin")
        .and_then(Node::text)
        .and_then(span_hours)
    {
        Some(hours) => doc.members.rejoin_cooldown_hours = hours,
        None => errors.push(format!(
            "{path}: `time_between_family_rejoin` is missing or not whole hours (d.hh:00:00)"
        )),
    }
    let mut levels: Vec<(u8, u64)> = Vec::new();
    for row in node.get("levels").map(Node::items).unwrap_or_default() {
        let Some(range) = row.get("experience_range") else {
            errors.push(format!("{path}: a level without `experience_range`"));
            continue;
        };
        let level = int::<u8>(row, path, "level", errors);
        let least = int::<u64>(range, path, "minimum", errors);
        if let (Some(level), Some(least)) = (level, least) {
            levels.push((level, least));
        }
    }
    levels.sort_unstable();
    if levels
        .iter()
        .zip(1_u8..)
        .any(|((level, _), expected)| *level != expected)
    {
        errors.push(format!("{path}: `levels` are not 1, 2, 3, ..."));
    }
    if !levels.is_empty() {
        doc.experience.levels = levels.iter().map(|&(_, least)| least).collect();
    }
    let mut upgrades = Vec::new();
    for row in node.get("upgrades").map(Node::items).unwrap_or_default() {
        let name = row.get("upgrade_type").and_then(Node::text).unwrap_or_default();
        let Some(&(_, kind)) = UPGRADE_TYPES.iter().find(|(known, _)| *known == name) else {
            errors.push(format!("{path}: upgrade type `{name}` is not one of the client's"));
            continue;
        };
        let level = int::<u8>(row, path, "upgrade_level", errors).and_then(|level| level.checked_add(1));
        let value = int::<u16>(row, path, "value", errors);
        if let (Some(level), Some(value)) = (level, value) {
            upgrades.push(FamilyUpgrade { kind, level, value });
        }
    }
    if !upgrades.is_empty() {
        upgrades.sort_by_key(|row| (row.kind, row.level));
        doc.upgrade = upgrades;
    }
    let _ = writeln!(
        report,
        "families.toml: fee {}, party {}, names {}-{}, deputies {}, rejoin {} h, {} levels, {} upgrade levels",
        doc.create.fee,
        doc.create.party_size,
        doc.create.name_min_chars,
        doc.create.name_max_chars,
        doc.members.max_deputies,
        doc.members.rejoin_cooldown_hours,
        doc.experience.levels.len(),
        doc.upgrade.len()
    );
    for (key, why) in [
        (
            "creation_is_group_required",
            "the client's texts require a party of `create.party_size`",
        ),
        ("keeper_limit", "no limit on keepers"),
        (
            "default_membership_capacity",
            "stored, never the limit: `members.base_capacity` is",
        ),
    ] {
        if let Some(value) = node.get(key).and_then(Node::text) {
            let _ = writeln!(report, "not converted, {path}: {key} = {value} ({why})");
        }
    }
    doc
}

/// `bazaar.toml`: the destination's (else the official values) with the reference's page size, throttles and listings
/// without a medal.
fn bazaar_rules(node: &Node, content: &Content, report: &mut String, errors: &mut Vec<String>) -> BazaarRulesDoc {
    let path = BAZAAR_CONFIGURATION;
    let mut doc = if content.bazaar_rules().is_present() {
        content.bazaar_rules().doc().clone()
    } else {
        BazaarRulesDoc::default()
    };
    if let Some(listings) = int(node, path, "maximum_listed_items", errors) {
        doc.without_medal.max_listings = listings;
    }
    if let Some(page) = int(node, path, "items_per_index", errors) {
        doc.page_size = page;
    }
    let seconds = |key, errors: &mut Vec<String>| int::<u32>(node, path, key, errors).map(|s| s.saturating_mul(1000));
    if let Some(ms) = seconds("delay_server_between_requests_in_secs", errors) {
        doc.request_throttle_ms = ms;
    }
    if let Some(ms) = seconds("delay_client_between_requests_in_secs", errors) {
        doc.list_throttle_ms = ms;
    }
    let _ = writeln!(
        report,
        "bazaar.toml: page {}, throttles {} ms and {} ms, {} listings without a medal",
        doc.page_size, doc.request_throttle_ms, doc.list_throttle_ms, doc.without_medal.max_listings
    );
    if let Some(value) = node.get("maximum_listed_items_medal").and_then(Node::text) {
        let _ = writeln!(
            report,
            "not converted, {path}: maximum_listed_items_medal = {value} (the client's text 11840: {} with a medal)",
            doc.with_medal.max_listings
        );
    }
    doc
}

#[cfg(test)]
mod tests {
    use super::span_hours;

    #[test]
    fn a_span_is_whole_hours() {
        assert_eq!(span_hours("1.00:00:00"), Some(24));
        assert_eq!(span_hours("3.00:00:00"), Some(72));
        assert_eq!(span_hours("12:00:00"), Some(12));
        assert_eq!(span_hours("1.00:30:00"), None);
        assert_eq!(span_hours("1.25:00:00"), None);
        assert_eq!(span_hours("x"), None);
    }
}
