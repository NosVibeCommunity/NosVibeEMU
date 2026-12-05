//! The rows of the client's data files (`Item.dat`, `Card.dat`, `Skill.dat`, `monster.dat`, `BCard.dat`), decoded from
//! their text archive (`docs/spec/content/import.md` §2).
//!
//! A row is a line starting with a tab: its key, then its values, separated by tabs (the client also takes spaces).
//! Other lines are separators (`#====`), the end mark `~`, or text lines (an item's or a skill's description keys). A
//! definition is a block of rows starting at its `VNUM` row.

use std::collections::BTreeMap;
use std::fmt;

/// One line of a data file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Line<'a> {
    /// A row: its key and values.
    Row(Row<'a>),
    /// Any other line, as it is.
    Text {
        /// Its line number, from 1.
        line: usize,
        /// Its text.
        text: &'a str,
    },
}

/// A row: `\t<key>\t<value>\t<value>...`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Row<'a> {
    /// Its line number, from 1.
    pub line: usize,
    /// Its key.
    pub key: &'a str,
    /// Its values.
    pub values: Vec<&'a str>,
}

/// The lines of a decoded file.
pub fn lines(text: &str) -> impl Iterator<Item = Line<'_>> {
    text.split('\n').enumerate().filter_map(|(index, line)| {
        let line_number = index + 1;
        let line = line.strip_suffix('\r').unwrap_or(line);
        match line.strip_prefix('\t') {
            Some(row) => {
                let mut parts = row.split(['\t', ' ']).filter(|part| !part.is_empty());
                let key = parts.next()?;
                Some(Line::Row(Row {
                    line: line_number,
                    key,
                    values: parts.collect(),
                }))
            }
            None if line.is_empty() => None,
            None => Some(Line::Text {
                line: line_number,
                text: line,
            }),
        }
    })
}

/// The blocks of a file: each from a row keyed `start` to the line before the next, with the lines between them. Lines
/// before the first block are left out (`Card.dat`'s header of text tables).
#[must_use]
pub fn blocks<'a>(text: &'a str, start: &str) -> Vec<Vec<Line<'a>>> {
    let mut blocks: Vec<Vec<Line<'a>>> = Vec::new();
    for line in lines(text) {
        match &line {
            Line::Row(row) if row.key == start => blocks.push(vec![line]),
            _ => {
                if let Some(block) = blocks.last_mut() {
                    block.push(line);
                }
            }
        }
    }
    blocks
}

/// A problem with the client's data: the file, the line and what is wrong.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DataError {
    /// The file.
    pub file: String,
    /// The line, from 1.
    pub line: usize,
    /// What is wrong.
    pub message: String,
}

impl fmt::Display for DataError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}:{}: {}", self.file, self.line, self.message)
    }
}

/// Why rows were kept in `unknown`, counted: `<row>[<position>]` or `<row> (not exact)`.
pub type Notes = BTreeMap<String, usize>;

/// The integer values of a row, handed out by position: what the mapping does not take, or takes but cannot write as
/// it is, sends the whole row to `unknown.<row>` ([`Take::finish`]).
#[derive(Debug)]
pub struct Take {
    /// The row's name in `unknown` (its key, lower case).
    name: String,
    values: Vec<i64>,
    used: Vec<bool>,
    lossy: bool,
}

impl Take {
    /// The values of a row, each an integer.
    ///
    /// # Errors
    ///
    /// A message for the first value that is not an integer.
    pub fn new(row: &Row<'_>) -> Result<Self, String> {
        let values = row
            .values
            .iter()
            .map(|value| {
                value
                    .parse::<i64>()
                    .map_err(|_| format!("`{value}` in row {} is not a number", row.key))
            })
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Self::of(row.key, values))
    }

    /// Values already read.
    #[must_use]
    pub fn of(key: &str, values: Vec<i64>) -> Self {
        Self {
            name: key.to_ascii_lowercase().replace('/', "_"),
            used: vec![false; values.len()],
            values,
            lossy: false,
        }
    }

    /// How many values the row has.
    #[must_use]
    pub fn len(&self) -> usize {
        self.values.len()
    }

    /// Whether the row has no value.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.values.is_empty()
    }

    /// The value at a position (0 past the end, as the client reads a short row), taken.
    pub fn get(&mut self, at: usize) -> i64 {
        if let Some(used) = self.used.get_mut(at) {
            *used = true;
        }
        self.values.get(at).copied().unwrap_or(0)
    }

    /// The value at a position without taking it.
    #[must_use]
    pub fn peek(&self, at: usize) -> i64 {
        self.values.get(at).copied().unwrap_or(0)
    }

    /// The value at a position as a `T`, taken; one that does not fit gives `T::default()` and keeps the row.
    pub fn int<T: TryFrom<i64> + Default>(&mut self, at: usize) -> T {
        let value = self.get(at);
        T::try_from(value).unwrap_or_else(|_| {
            self.lossy = true;
            T::default()
        })
    }

    /// Marks the row as not written exactly: it is kept whole in `unknown`.
    pub fn keep(&mut self) {
        self.lossy = true;
    }

    /// Takes a position whose value only says what the others are (the mapping reads it, no field holds it).
    pub fn consume(&mut self, at: usize) {
        if let Some(used) = self.used.get_mut(at) {
            *used = true;
        }
    }

    /// Ends the row: when a value is not written exactly, or a position no field takes holds anything but 0, the whole
    /// row goes to `unknown.<row>`. `notes` counts why: `<row>[<position>]` for each such position, `<row> (not
    /// exact)` for a value not written exactly.
    pub fn finish(self, unknown: &mut BTreeMap<String, Vec<i64>>, notes: &mut Notes) {
        let mut kept = self.lossy;
        if self.lossy {
            *notes.entry(format!("{} (not exact)", self.name)).or_default() += 1;
        }
        for (at, (&value, &used)) in self.values.iter().zip(&self.used).enumerate() {
            if !used && value != 0 {
                kept = true;
                *notes.entry(format!("{}[{at}]", self.name)).or_default() += 1;
            }
        }
        if kept {
            unknown.insert(self.name, self.values);
        }
    }
}

/// The number of a client text key, `zts<n>e`.
#[must_use]
pub fn text_key(key: &str) -> Option<u32> {
    let digits = key.strip_prefix("zts")?.strip_suffix('e')?;
    let canonical = !digits.is_empty() && digits.bytes().all(|byte| byte.is_ascii_digit()) && !digits.starts_with('0');
    canonical.then(|| digits.parse().ok()).flatten()
}
