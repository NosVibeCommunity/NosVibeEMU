//! English shop names (`docs/spec/content/capture.md` §6): the capture's names are French, some with characters lost
//! (U+FFFD); the client's French and English (`uk`) language tables give the English text of the same key.

use proto::Codepage;
use std::collections::{BTreeMap, BTreeSet};

/// The language tables searched: the NPCs' names and their dialogs' texts.
pub const TABLES: [&str; 2] = ["npctalk", "monster"];

/// The file of a table in a language (`_code_fr_npctalk.txt`).
#[must_use]
pub fn file(lang: &str, table: &str) -> String {
    format!("_code_{lang}_{table}.txt")
}

/// What a lookup found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum English {
    /// One English text.
    One(String),
    /// Several: the French text has several translations.
    Several(Vec<String>),
    /// None.
    None,
}

/// The English text of each French text of the tables.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    english: BTreeMap<String, BTreeSet<String>>,
}

impl Names {
    /// The pairs of tables (French bytes, English bytes) of the client, in Windows-1252, `key\ttext` lines.
    #[must_use]
    pub fn from_tables(tables: &[(&[u8], &[u8])]) -> Self {
        let mut english: BTreeMap<String, BTreeSet<String>> = BTreeMap::new();
        for (french, uk) in tables {
            let uk = rows(uk);
            for (key, text) in rows(french) {
                if let Some(translation) = uk.get(&key).filter(|text| !text.is_empty()) {
                    english.entry(text).or_default().insert(translation.clone());
                }
            }
        }
        Self { english }
    }

    /// The English of a captured French name: an exact match, or one where each lost character (U+FFFD) stands for
    /// any one character.
    #[must_use]
    pub fn english(&self, captured: &str) -> English {
        let mut found = BTreeSet::new();
        if captured.contains('\u{fffd}') {
            let pattern: Vec<char> = captured.chars().collect();
            for (french, texts) in &self.english {
                if french.chars().count() == pattern.len()
                    && french
                        .chars()
                        .zip(&pattern)
                        .all(|(have, want)| *want == '\u{fffd}' || have == *want)
                {
                    found.extend(texts.iter().cloned());
                }
            }
        } else if let Some(texts) = self.english.get(captured) {
            found.extend(texts.iter().cloned());
        }
        let mut found: Vec<String> = found.into_iter().collect();
        match found.len() {
            0 => English::None,
            1 => English::One(found.remove(0)),
            _ => English::Several(found),
        }
    }
}

/// The rows of a table: key and text, lines ended by CR or LF.
fn rows(bytes: &[u8]) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in bytes.split(|byte| *byte == b'\r' || *byte == b'\n') {
        let Some(tab) = line.iter().position(|byte| *byte == b'\t') else {
            continue;
        };
        let mut key = String::new();
        let mut text = String::new();
        Codepage::Windows1252.decode_into(&line[..tab], &mut key);
        Codepage::Windows1252.decode_into(&line[tab + 1..], &mut text);
        out.insert(key, text.trim().to_owned());
    }
    out
}
