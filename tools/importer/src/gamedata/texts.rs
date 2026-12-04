//! The client's texts: `NSlangData_<LANG>.NOS` (the `zts<n>e` keys of each data file) and `NScliData_<LANG>.NOS` (the
//! constant strings), turned into UTF-8 `texts/<lang>/<table>.txt` files (`docs/spec/content/import.md` §8; D59).

use crate::text_archive::TextArchive;
use content::Lang;
use ids::TextTable;
use proto::Codepage;
use std::collections::BTreeMap;

/// The record of each table in a language archive (`_code_<lang>_<name>.txt`), and the constant strings' record.
const TABLES: [(TextTable, &str); 5] = [
    (TextTable::Item, "Item"),
    (TextTable::Card, "Card"),
    (TextTable::Skill, "Skill"),
    (TextTable::Monster, "monster"),
    (TextTable::BCard, "BCard"),
];

/// The constant strings' record in `NScliData_<LANG>.NOS`.
pub const CONSTANT_STRINGS: &str = "conststring.dat";

/// The code page of a language's texts. Source: the reference server's client tools (their encoding per locale: cz and
/// pl Windows-1250, tr Windows-1254, the others Windows-1252); checked on the owner's client: the Italian, Czech and
/// Turkish texts read as words in these and not in the others.
#[must_use]
pub const fn codepage(lang: Lang) -> Codepage {
    match lang {
        Lang::Cz | Lang::Pl => Codepage::Windows1250,
        Lang::Tr => Codepage::Windows1254,
        Lang::De | Lang::Es | Lang::Fr | Lang::It | Lang::Uk => Codepage::Windows1252,
    }
}

/// The client's code of a language in file names (`NSlangData_UK.NOS`).
#[must_use]
pub fn file_code(lang: Lang) -> String {
    lang.code().to_ascii_uppercase()
}

/// One table of one language: its texts by number.
#[derive(Debug, Default)]
pub struct Table {
    /// The texts by number.
    pub texts: BTreeMap<u32, String>,
    /// Rows the client skips (no key, or a key that is not `zts<n>e` or a number), counted.
    pub skipped: usize,
    /// Texts whose trailing carriage return was dropped (the text file cannot keep one at a line end), counted.
    pub trimmed: usize,
}

impl Table {
    /// The file's bytes: `<number>\t<text>` lines in number order.
    #[must_use]
    pub fn to_file(&self) -> Vec<u8> {
        let mut out = String::with_capacity(self.texts.values().map(|text| text.len() + 8).sum());
        for (number, text) in &self.texts {
            out.push_str(&number.to_string());
            out.push('\t');
            out.push_str(text);
            out.push('\n');
        }
        out.into_bytes()
    }
}

/// The tables of a language archive (`NSlangData_<LANG>.NOS`): each of [`TABLES`] the archive has.
///
/// # Errors
///
/// A message when a record cannot be decoded.
pub fn language(archive: &TextArchive<'_>, lang: Lang) -> Result<Vec<(TextTable, Table)>, String> {
    let mut tables = Vec::new();
    for (table, name) in TABLES {
        let record_name = format!("_code_{}_{name}.txt", lang.code());
        let Some(record) = archive.find(&record_name) else {
            continue;
        };
        let rows = record.rows().map_err(|error| format!("{record_name}: {error}"))?;
        tables.push((table, read(&rows, codepage(lang), b'\t', crate::dat::text_key)));
    }
    Ok(tables)
}

/// The constant strings of `NScliData_<LANG>.NOS`: `<number>\v<text>` rows.
///
/// # Errors
///
/// A message when the record is missing or cannot be decoded.
pub fn constant_strings(archive: &TextArchive<'_>, lang: Lang) -> Result<Table, String> {
    let record = archive
        .find(CONSTANT_STRINGS)
        .ok_or_else(|| format!("no {CONSTANT_STRINGS}"))?;
    let rows = record.rows().map_err(|error| format!("{CONSTANT_STRINGS}: {error}"))?;
    Ok(read(&rows, codepage(lang), 0x0B, |key| {
        let canonical =
            !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_digit()) && (key == "0" || !key.starts_with('0'));
        canonical.then(|| key.parse().ok()).flatten()
    }))
}

/// Rows of `<key><separator><text>`, decoded from the code page. The client skips rows without the separator or with
/// a key it does not read; a key twice keeps its first text, as the client's lookup finds it.
fn read(rows: &[u8], codepage: Codepage, separator: u8, number: impl Fn(&str) -> Option<u32>) -> Table {
    let mut table = Table::default();
    let mut text = String::new();
    for row in rows.split(|&byte| byte == b'\n') {
        if row.is_empty() {
            continue;
        }
        let Some(at) = row.iter().position(|&byte| byte == separator) else {
            table.skipped += 1;
            continue;
        };
        let (key, value) = (row.get(..at).unwrap_or_default(), row.get(at + 1..).unwrap_or_default());
        let Some(key) = core::str::from_utf8(key).ok().and_then(&number) else {
            table.skipped += 1;
            continue;
        };
        let value = match value.strip_suffix(b"\r") {
            Some(value) => {
                table.trimmed += 1;
                value
            }
            None => value,
        };
        text.clear();
        codepage.decode_into(value, &mut text);
        table.texts.entry(key).or_insert_with(|| text.clone());
    }
    table
}
