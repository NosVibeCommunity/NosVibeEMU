//! `BCard.dat` to `bcards.toml`: per sub-type, the keys of its text and negative text and its value format
//! (`docs/spec/content/import.md` §9). Source: the reference server's BCard reader (its BCard codec) and the
//! catalogue §5 (`LIST<k>-1` the text, `LIST<k>-2` the negative text, `DESC` the value format of each sub-type).

use crate::dat::{DataError, Line, Row, text_key};
use content::TemplateDoc;
use content::effects::BCardId;

/// The file.
pub const FILE: &str = "BCard.dat";

/// What the templates leave out, counted for the import report.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Skipped {
    /// Sub-types outside the client's table (`effects::BCardId`).
    pub outside: usize,
    /// Sub-types without a text row.
    pub without_text: usize,
    /// Sub-types whose negative text is their text (no `LIST<k>-2` row, or the `LIST<k>-1` row twice).
    pub same_negative: usize,
}

/// The templates of every type's block, by sub-type, and what is left out.
///
/// # Errors
///
/// A `VNUM` or `DESC` value that is not a number.
pub fn templates(blocks: Vec<Vec<Line<'_>>>) -> Result<(Vec<TemplateDoc>, Skipped), DataError> {
    let mut templates = Vec::new();
    let mut skipped = Skipped::default();
    for block in blocks {
        let rows: Vec<&Row<'_>> = block
            .iter()
            .filter_map(|line| match line {
                Line::Row(row) => Some(row),
                Line::Text { .. } => None,
            })
            .collect();
        let Some(vnum) = rows.first() else { continue };
        let error = |row: &Row<'_>, message: String| DataError {
            file: FILE.to_owned(),
            line: row.line,
            message,
        };
        let kind: u8 = vnum
            .values
            .first()
            .and_then(|value| value.parse().ok())
            .ok_or_else(|| error(vnum, "a type number".to_owned()))?;
        let formats: Vec<u8> = match rows.iter().find(|row| row.key == "DESC") {
            Some(desc) => desc
                .values
                .iter()
                .map(|value| {
                    value
                        .parse()
                        .map_err(|_| error(desc, format!("value format `{value}`")))
                })
                .collect::<Result<_, _>>()?,
            None => Vec::new(),
        };
        let text = |name: &str| {
            rows.iter()
                .filter(|row| row.key == name)
                .find_map(|row| row.values.first().and_then(|value| text_key(value)))
        };
        for sub in 1..=u8::try_from(formats.len().max(5)).unwrap_or(u8::MAX) {
            let Some(positive) = text(&format!("LIST{sub}-1")) else {
                if sub <= 5 {
                    skipped.without_text += 1;
                }
                continue;
            };
            if BCardId::new(kind, sub).is_none() {
                skipped.outside += 1;
                continue;
            }
            let negative = match text(&format!("LIST{sub}-2")) {
                Some(negative) => negative,
                None => {
                    skipped.same_negative += 1;
                    positive
                }
            };
            if negative == positive {
                skipped.same_negative += usize::from(text(&format!("LIST{sub}-2")).is_some());
            }
            templates.push(TemplateDoc {
                id: format!("{kind}.{sub}"),
                text: positive,
                negative,
                format: formats.get(usize::from(sub - 1)).copied().unwrap_or(0),
            });
        }
    }
    Ok((templates, skipped))
}
