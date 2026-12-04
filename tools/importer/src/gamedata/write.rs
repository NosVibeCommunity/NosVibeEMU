//! Writing content documents: one `[[<array>]]` table per definition, its keys in the order of its document's fields,
//! nested values inline (`crit = { chance = 4, damage = 70 }`, `effects = [{ bcard = "3.1", first = 20 }]`).

use std::collections::BTreeMap;
use toml::{Table, Value};

/// A document of `[[array]]` tables (the definitions as TOML tables: `Table::try_from(&doc)`), after a comment header
/// (each line of `header` a `# ` line).
#[must_use]
pub fn tables(array: &str, header: &str, docs: &[Table], order: &[&str]) -> String {
    let mut out = String::with_capacity(docs.len() * 160 + header.len() + 2);
    for line in header.lines() {
        out.push_str("# ");
        out.push_str(line);
        out.push('\n');
    }
    for table in docs {
        out.push_str("\n[[");
        out.push_str(array);
        out.push_str("]]\n");
        keys(&mut out, table, order);
    }
    out
}

/// A document of top-level keys (`weapon = { .. }`) followed by `[[array]]` tables, for the one-document kinds (the
/// document as a TOML table: `Table::try_from(&doc)`).
///
/// # Errors
///
/// A message when an array holds a value that is not a table.
pub fn document(header: &str, table: &Table, arrays: &[(&str, &[&str])]) -> Result<String, String> {
    let mut out = String::new();
    for line in header.lines() {
        out.push_str("# ");
        out.push_str(line);
        out.push('\n');
    }
    let plain: Table = table
        .iter()
        .filter(|(key, _)| !arrays.iter().any(|(array, _)| array == key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    if !plain.is_empty() {
        out.push('\n');
        keys(&mut out, &plain, &[]);
    }
    for (array, order) in arrays {
        let Some(Value::Array(items)) = table.get(*array) else {
            continue;
        };
        for item in items {
            let Value::Table(item) = item else {
                return Err(format!("{array} holds a value that is not a table"));
            };
            out.push_str("\n[[");
            out.push_str(array);
            out.push_str("]]\n");
            keys(&mut out, item, order);
        }
    }
    Ok(out)
}

/// The keys of a table, `key = value` per line: those of `order` first in that order, then the others by name.
fn keys(out: &mut String, table: &Table, order: &[&str]) {
    let mut rest: BTreeMap<&str, &Value> = table.iter().map(|(key, value)| (key.as_str(), value)).collect();
    for key in order {
        if let Some(value) = rest.remove(key) {
            line(out, key, value);
        }
    }
    for (key, value) in rest {
        line(out, key, value);
    }
}

fn line(out: &mut String, key: &str, value: &Value) {
    out.push_str(key);
    out.push_str(" = ");
    out.push_str(&value.to_string());
    out.push('\n');
}

/// The thousands file of an ID: `00`, `13`, `100`.
#[must_use]
pub fn thousands(id: u32) -> String {
    format!("{:02}", id / 1000)
}
