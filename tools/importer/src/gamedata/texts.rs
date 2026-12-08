//! The client's texts: `data/client/lang/_code_<lang>_<table>.txt` (the `zts<n>e` keys of each data file, unpacked
//! from `NSlangData_<LANG>.NOS`) and `data/client/lang/<lang>_conststring.dat` (the constant strings, unpacked from
//! `NScliData_<LANG>.NOS`), turned into UTF-8 `texts/<lang>/<table>.txt` files (`docs/spec/content/import.md` §8).

use content::Lang;
use ids::TextTable;
use proto::Codepage;
use std::collections::BTreeMap;

/// The file of each table in `data/client/lang/` (`_code_<lang>_<name>.txt`).
pub const TABLES: [(TextTable, &str); 5] = [
    (TextTable::Item, "Item"),
    (TextTable::Card, "Card"),
    (TextTable::Skill, "Skill"),
    (TextTable::Monster, "monster"),
    (TextTable::BCard, "BCard"),
];

/// The constant strings' record in `NScliData_<LANG>.NOS`; unpacked as `<lang>_conststring.dat`.
pub const CONSTANT_STRINGS: &str = "conststring.dat";

/// The file of a table of a language in `data/client/lang/`.
#[must_use]
pub fn table_file(lang: Lang, name: &str) -> String {
    format!("_code_{}_{name}.txt", lang.code())
}

/// The file of a language's constant strings in `data/client/lang/`.
#[must_use]
pub fn constant_strings_file(lang: Lang) -> String {
    format!("{}_{CONSTANT_STRINGS}", lang.code())
}

/// The code page of a language's texts: cz and pl Windows-1250, tr Windows-1254, the others Windows-1252. Checked on
/// the owner's client: the Italian, Czech and Turkish texts read as words in these and not in the others.
#[must_use]
pub const fn codepage(lang: Lang) -> Codepage {
    match lang {
        Lang::Cz | Lang::Pl => Codepage::Windows1250,
        Lang::Tr => Codepage::Windows1254,
        Lang::De | Lang::Es | Lang::Fr | Lang::It | Lang::Uk => Codepage::Windows1252,
    }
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

/// A table of a language from its rows (`<key>\t<text>`, each ending in `\n`).
#[must_use]
pub fn table(rows: &[u8], lang: Lang) -> Table {
    read(rows, codepage(lang), b'\t', crate::dat::text_key)
}

/// The constant strings of a language from their rows (`<number>\v<text>`, each ending in `\n`).
#[must_use]
pub fn constant_strings(rows: &[u8], lang: Lang) -> Table {
    read(rows, codepage(lang), 0x0B, |key| {
        let canonical =
            !key.is_empty() && key.bytes().all(|byte| byte.is_ascii_digit()) && (key == "0" || !key.starts_with('0'));
        canonical.then(|| key.parse().ok()).flatten()
    })
}

/// The rows of one of the client's unpacked text files (`data/client/`), each ending in `\n`, as the importer reads
/// them: the file's rows end in `\r`, as the client's own unpacking writes them; a `\n` of a text ends a row too, as
/// it does in the packed record; the text stops at its first NUL byte.
#[must_use]
pub fn rows(bytes: &[u8]) -> Vec<u8> {
    let text = bytes
        .iter()
        .position(|&byte| byte == 0)
        .map_or(bytes, |end| bytes.get(..end).unwrap_or_default());
    let mut rows: Vec<u8> = text
        .iter()
        .map(|&byte| if byte == b'\r' { b'\n' } else { byte })
        .collect();
    if rows.last().is_some_and(|&last| last != b'\n') {
        rows.push(b'\n');
    }
    rows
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
