//! One definition's block of rows, handed out by key: each row is taken once, and the rows the mapping does not take
//! are kept in `unknown`, so nothing of the client's data is dropped (`docs/spec/content/import.md` §2).

use crate::dat::{DataError, Line, Notes, Row, Take, text_key};
use std::collections::BTreeMap;

/// A definition's rows and text lines.
#[derive(Debug)]
pub struct Block<'a> {
    file: &'static str,
    /// The line of its first row.
    line: usize,
    rows: Vec<(Row<'a>, bool)>,
    texts: Vec<(usize, &'a str)>,
}

impl<'a> Block<'a> {
    /// The block of lines read from `file`.
    #[must_use]
    pub fn new(file: &'static str, lines: Vec<Line<'a>>) -> Self {
        let mut rows = Vec::new();
        let mut texts = Vec::new();
        for line in lines {
            match line {
                Line::Row(row) => rows.push((row, false)),
                // Separators and the end mark are the file's, not the block's.
                Line::Text { text, .. } if text.starts_with('#') || text == "~" => {}
                Line::Text { line, text } => texts.push((line, text)),
            }
        }
        let line = rows.first().map_or(0, |(row, _)| row.line);
        Self {
            file,
            line,
            rows,
            texts,
        }
    }

    /// The line of its first row.
    #[must_use]
    pub const fn line(&self) -> usize {
        self.line
    }

    /// A problem at a line of the block.
    #[must_use]
    pub fn error(&self, line: usize, message: impl Into<String>) -> DataError {
        DataError {
            file: self.file.to_owned(),
            line,
            message: message.into(),
        }
    }

    /// The first row of a key not taken yet, taken.
    pub fn row(&mut self, key: &str) -> Option<Row<'a>> {
        let (row, taken) = self.rows.iter_mut().find(|(row, taken)| !*taken && row.key == key)?;
        *taken = true;
        Some(row.clone())
    }

    /// The first row of a key as integers, taken; an absent row is an empty one.
    ///
    /// # Errors
    ///
    /// A value that is not an integer.
    pub fn take(&mut self, key: &str) -> Result<Take, DataError> {
        match self.row(key) {
            Some(row) => Take::new(&row).map_err(|message| self.error(row.line, message)),
            None => Ok(Take::of(key, Vec::new())),
        }
    }

    /// The text key of a row's first value (`zts3e` is 3), taken; `None` when the row is absent or holds no key.
    pub fn key(&mut self, key: &str) -> Option<(u32, Row<'a>)> {
        let row = self.row(key)?;
        let number = row.values.first().and_then(|value| text_key(value))?;
        Some((number, row))
    }

    /// The text lines of the block (description keys), in order.
    #[must_use]
    pub fn texts(&self) -> &[(usize, &'a str)] {
        &self.texts
    }

    /// Ends the block: every row not taken that holds anything but zeros goes to `unknown.<key>` (its values as
    /// integers; a second row of a key gets `<key>_2`, ...).
    ///
    /// # Errors
    ///
    /// A row not taken whose values are not integers.
    pub fn finish(self, unknown: &mut BTreeMap<String, Vec<i64>>, notes: &mut Notes) -> Result<(), DataError> {
        for (row, taken) in &self.rows {
            if *taken || row.key == "END" {
                continue;
            }
            let take = Take::new(row).map_err(|message| self.error(row.line, message))?;
            // A row of zeros says nothing the absent row would not.
            if (0..take.len()).all(|at| take.peek(at) == 0) {
                continue;
            }
            let mut name = row.key.to_ascii_lowercase().replace('/', "_");
            let mut n = 1;
            while unknown.contains_key(&name) {
                n += 1;
                name = format!("{}_{n}", row.key.to_ascii_lowercase().replace('/', "_"));
            }
            let mut values = Vec::with_capacity(take.len());
            let mut take = take;
            for at in 0..take.len() {
                values.push(take.get(at));
            }
            *notes.entry(format!("{name} (row)")).or_default() += 1;
            unknown.insert(name, values);
        }
        Ok(())
    }
}
