//! The decode table as a whole: total, typed by the client's value formats, ids never summed (D60, catalogue §2.1).

use effects::decode::{Field, Meaning, row};
use effects::{Inert, Op, ServerId, Stacking};

/// Every one of the 1,314 server ids has exactly one row, at its own position.
#[test]
fn every_server_id_has_exactly_one_row() {
    let mut seen = 0;
    for id in ServerId::all() {
        assert_eq!(row(id).id, id, "the row at {id}'s position is another id's");
        seen += 1;
    }
    assert_eq!(seen, 1314);
}

/// Rows whose values the data uses otherwise than their template's value format says, each with its source
/// (catalogue §1, §4.6, §5 "texts that contradict their data").
const BEYOND_FORMAT: [(&str, &str); 13] = [
    ("12.51", "s is the card that ends (the buff itself)"),
    ("12.52", "s is the card that ends (the buff itself)"),
    ("29.51", "s is the card removed after f attacks"),
    ("29.52", "s is the card removed after f attacks"),
    ("48.11", "s is the bomb's monster"),
    ("48.12", "s is the bomb's monster"),
    ("48.21", "s is the fire mines' monster"),
    ("48.22", "s is the fire mines' monster"),
    (
        "55.12",
        "f is the card that ends after s × 1,000 damage (an editor note as text)",
    ),
    ("65.12", "Team Arena cards store 100 and 30–50, which match no text"),
    ("92.52", "the text contradicts the data"),
    ("107.11", "s is the card that ends when the armour is used up"),
    ("107.12", "s is the card that ends when the armour is used up"),
];

/// Types whose every sub-type and sign is a rune power: the rune data stores the card the power applies as the second
/// value, which no template shows (`docs/spec/content/format.md` §2, `upgrades/runes.toml`; `import.md` §10; catalogue
/// 105.x–106.x, 116.x–117.x "s = card id").
const RUNE_POWERS: [u8; 4] = [105, 106, 116, 117];

/// The client's value formats (catalogue §5): 0 shows no value, 3 a monster from the second value (and the first
/// for type 46), 4 a card from the second, 5 a race from the first, 6 a skill from the second, 7 cards from the
/// first (and second), 8 a raid from the first. A row types those values so, and names no definition its format
/// does not show, unless it is listed above. Empty and unknown rows read nothing.
#[test]
fn rows_fit_their_value_format() {
    let mut wrong: Vec<String> = Vec::new();
    for id in ServerId::all() {
        let row = row(id);
        if matches!(row.meaning, Meaning::Inert(Inert::Empty | Inert::Unknown)) {
            continue;
        }
        let (first, second) = (row.first, row.second);
        let fits = match row.format {
            0 => !matches!(second, Field::Amount | Field::Less),
            3 => second == Field::Monster,
            4 => second == Field::Card,
            5 => first == Field::Race,
            6 => second == Field::Skill,
            7 => first == Field::Card,
            8 => first == Field::Raid,
            _ => true,
        };
        let allowed = |field: Field| match field {
            Field::Card => matches!(row.format, 4 | 7),
            Field::Skill => row.format == 6,
            Field::Monster => row.format == 3,
            Field::Race => row.format == 5,
            Field::Raid => row.format == 8,
            _ => true,
        };
        let listed = BEYOND_FORMAT.iter().any(|(listed, _)| *listed == id.to_string())
            || RUNE_POWERS.contains(&id.bcard().kind()) && second == Field::Card;
        if !(fits && allowed(first) && allowed(second) || listed) {
            wrong.push(format!(
                "{id} (format {}: {} / {})",
                row.format,
                first.name(),
                second.name()
            ));
        }
    }
    assert!(
        wrong.is_empty(),
        "rows outside their value format: {}",
        wrong.join(", ")
    );
}

/// Stat and bucket rows without an amount, each with its reason (catalogue §6.1).
const NO_AMOUNT: [(&str, &str); 9] = [
    ("17.21", "morale doubled or halved: the value is a factor"),
    ("17.22", "morale doubled or halved: the value is a factor"),
    ("34.51", "damage changed by missing HP % ÷ f: f is a divisor"),
    ("34.52", "damage changed by missing HP % ÷ f: f is a divisor"),
    ("64.51", "the cards carry no value; the chance is unknown"),
    ("64.52", "the cards carry no value; the chance is unknown"),
    ("65.12", "Team Arena cards: values match no text"),
    ("66.21", "how much the attacker's buffs are reduced is unknown"),
    ("66.22", "how much the attacker's buffs are reduced is unknown"),
];

/// A stat or bucket row has a value to add, unless its template shows none or it is listed above.
#[test]
fn stats_and_buckets_have_an_amount() {
    let mut missing: Vec<String> = Vec::new();
    for id in ServerId::all() {
        let row = row(id);
        if !matches!(row.meaning, Meaning::Stat(..) | Meaning::Damage(..)) || row.format == 0 {
            continue;
        }
        let has_amount = [row.first, row.second]
            .iter()
            .any(|field| matches!(field, Field::Amount | Field::Less));
        let listed = NO_AMOUNT.iter().any(|(listed, _)| *listed == id.to_string());
        if !(has_amount || listed) {
            missing.push(id.to_string());
        }
    }
    assert!(
        missing.is_empty(),
        "stat or bucket rows without an amount: {}",
        missing.join(", ")
    );
}

/// R4: card, skill, monster, race and raid ids, thresholds, levels and stack limits stay per source, never summed.
#[test]
fn ids_and_thresholds_are_never_summed() {
    for id in ServerId::all() {
        let row = row(id);
        let per_source = [row.first, row.second]
            .iter()
            .any(|field| field.is_id() || matches!(field, Field::Threshold | Field::Level | Field::Stacks));
        if per_source {
            assert_ne!(
                row.stacking,
                Stacking::Sum,
                "{id} adds a field that must stay per source"
            );
        }
    }
}

/// A value that replaces another is never summed with other sources.
#[test]
fn set_values_are_not_summed() {
    for id in ServerId::all() {
        if let Meaning::Stat(_, Op::Set) | Meaning::Damage(_, Op::Set) = row(id).meaning {
            assert_ne!(row(id).stacking, Stacking::Sum, "{id} sets a value but sums");
        }
    }
}
