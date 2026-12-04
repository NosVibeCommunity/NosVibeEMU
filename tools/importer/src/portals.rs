//! `importer portals`: the reference server's portal files converted to portal documents, once (decision D21 in
//! `docs/plan/phase-2.md`: the converted file is ours from then on and is edited by hand).
//!
//! Source: reference server, portal import file and portal object (the folder `map_portals/`, every `.yaml` or
//! `.yml` file under it, keys in `snake_case`), its import extensions (portal to DTO) and the map instance's portal
//! loading. The fields and their defaults are those of its portal object: a missing `type` is `0`, a missing
//! `is_disabled` is `false`, a missing cell coordinate is `0` (its files leave out values that are `0`: the stairs of
//! a dungeon's floors stand on row 0). Map numbers are required here: a missing one is `0` there, which no map is.

pub mod yaml;

use core::fmt;
use std::fmt::Write as _;
use yaml::{Item, Scalar, YamlError};

/// One portal file: its path (as shown in reports and written in comments) and its text.
#[derive(Debug)]
pub struct SourceFile {
    /// The path, relative to the folder converted.
    pub path: String,
    /// The text.
    pub text: String,
}

/// A converted portal, numbered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Portal {
    /// Its ID: the converter numbers portals from 1, files in path order, items in file order.
    pub id: u32,
    /// The file it comes from.
    pub file: String,
    /// The line of its item.
    pub line: usize,
    /// The map it stands on.
    pub map: u16,
    /// Its cell.
    pub cell: (u16, u16),
    /// The map it leads to.
    pub to_map: u16,
    /// The cell it leads to; none for a random walkable cell (`-1, -1` there).
    pub to_cell: Option<(u16, u16)>,
    /// The client's type code.
    pub kind: i8,
    /// Whether it is shown as disabled.
    pub disabled: bool,
}

/// A field the reference server has and the portal documents do not: it is dropped, and reported.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dropped {
    /// The file.
    pub file: String,
    /// The line of the field.
    pub line: usize,
    /// The key.
    pub key: &'static str,
}

/// What is wrong with a field.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FieldError {
    /// A key the reference server does not know (it refuses the file too).
    Unknown,
    /// A required key is missing.
    Missing,
    /// Not an integer.
    NotAnInteger,
    /// Not `true` or `false`.
    NotABoolean,
    /// An integer outside the field's range (map numbers `0..=65535`, cells `0..=32767`, types `-128..=127`).
    OutOfRange,
    /// One destination coordinate is `-1` and the other is not.
    HalfRandom,
}

/// Why a file, or an item of it, is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ConvertError {
    /// The file is not the YAML of a portal file.
    Yaml {
        /// The file.
        file: String,
        /// What the reader refused.
        error: YamlError,
    },
    /// A field of an item.
    Field {
        /// The file.
        file: String,
        /// The line.
        line: usize,
        /// The key.
        key: String,
        /// What is wrong.
        error: FieldError,
    },
}

impl fmt::Display for ConvertError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Yaml { file, error } => write!(f, "{file}: {error}"),
            Self::Field { file, line, key, error } => {
                let what = match error {
                    FieldError::Unknown => "is not a portal field",
                    FieldError::Missing => "is missing",
                    FieldError::NotAnInteger => "is not an integer",
                    FieldError::NotABoolean => "is not true or false",
                    FieldError::OutOfRange => "is out of range",
                    FieldError::HalfRandom => "is -1 while the other destination coordinate is not",
                };
                write!(f, "{file}:{line}: {key} {what}")
            }
        }
    }
}

impl std::error::Error for ConvertError {}

/// What a conversion gives.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Converted {
    /// The portals, numbered.
    pub portals: Vec<Portal>,
    /// The fields dropped.
    pub dropped: Vec<Dropped>,
}

/// The keys of the reference server's portal object.
const KEYS: [&str; 10] = [
    "source_map_id",
    "source_map_x",
    "source_map_y",
    "destination_map_id",
    "destination_map_x",
    "destination_map_y",
    "type",
    "is_disabled",
    "raid_type",
    "map_name_id",
];

/// The keys our documents have no field for.
const DROPPED: [&str; 2] = ["raid_type", "map_name_id"];

/// Converts every file, in path order.
///
/// # Errors
///
/// Every problem of every file; nothing is converted when there is one.
pub fn convert(mut files: Vec<SourceFile>) -> Result<Converted, Vec<ConvertError>> {
    files.sort_by(|a, b| a.path.cmp(&b.path));
    let mut out = Converted::default();
    let mut errors = Vec::new();
    for file in &files {
        let items = match yaml::read(&file.text) {
            Ok(items) => items,
            Err(error) => {
                errors.push(ConvertError::Yaml {
                    file: file.path.clone(),
                    error,
                });
                continue;
            }
        };
        for item in items {
            match portal(&file.path, &item, &mut out.dropped) {
                Ok(mut portal) => {
                    // Numbered from 1; a folder of more than `u32::MAX` portals does not exist.
                    portal.id = u32::try_from(out.portals.len() + 1).unwrap_or(u32::MAX);
                    out.portals.push(portal);
                }
                Err(mut item_errors) => errors.append(&mut item_errors),
            }
        }
    }
    if errors.is_empty() { Ok(out) } else { Err(errors) }
}

/// One item, as a portal (its ID is set by the caller).
fn portal(file: &str, item: &Item, dropped: &mut Vec<Dropped>) -> Result<Portal, Vec<ConvertError>> {
    let mut errors = Vec::new();
    let mut error = |line: usize, key: &str, error| {
        errors.push(ConvertError::Field {
            file: file.to_owned(),
            line,
            key: key.to_owned(),
            error,
        });
    };
    for field in &item.fields {
        if !KEYS.contains(&field.key.as_str()) {
            error(field.line, &field.key, FieldError::Unknown);
        }
        if let Some(&key) = DROPPED.iter().find(|&&key| key == field.key)
            && field.value != Scalar::Null
        {
            dropped.push(Dropped {
                file: file.to_owned(),
                line: field.line,
                key,
            });
        }
    }
    let mut int = |key: &'static str, low: i64, high: i64, default: Option<i64>| -> Option<i64> {
        let Some(field) = item.fields.iter().find(|field| field.key == key) else {
            if default.is_none() {
                error(item.line, key, FieldError::Missing);
            }
            return default;
        };
        let Scalar::Text(text) = &field.value else {
            error(field.line, key, FieldError::Missing);
            return None;
        };
        let Some(value) = integer(text) else {
            error(field.line, key, FieldError::NotAnInteger);
            return None;
        };
        if !(low..=high).contains(&value) {
            error(field.line, key, FieldError::OutOfRange);
            return None;
        }
        Some(value)
    };
    let map_number = (0, i64::from(u16::MAX));
    let cell = (0, i64::from(i16::MAX));
    let map = int("source_map_id", map_number.0, map_number.1, None);
    let x = int("source_map_x", cell.0, cell.1, Some(0));
    let y = int("source_map_y", cell.0, cell.1, Some(0));
    let to_map = int("destination_map_id", map_number.0, map_number.1, None);
    let to_x = int("destination_map_x", -1, cell.1, Some(0));
    let to_y = int("destination_map_y", -1, cell.1, Some(0));
    let kind = int("type", i64::from(i8::MIN), i64::from(i8::MAX), Some(0));
    let disabled = match item.fields.iter().find(|field| field.key == "is_disabled") {
        None => Some(false),
        Some(field) => {
            let value = match &field.value {
                Scalar::Text(text) => boolean(text),
                Scalar::Null => None,
            };
            if value.is_none() {
                error(field.line, "is_disabled", FieldError::NotABoolean);
            }
            value
        }
    };
    let to_cell = match (to_x, to_y) {
        (Some(-1), Some(-1)) => Some(None),
        (Some(-1), Some(_)) | (Some(_), Some(-1)) => {
            error(item.line, "destination_map_x", FieldError::HalfRandom);
            None
        }
        (Some(x), Some(y)) => Some(Some((x, y))),
        _ => None,
    };
    let narrow = |value: i64| u16::try_from(value).ok();
    let built = (|| {
        Some(Portal {
            id: 0,
            file: file.to_owned(),
            line: item.line,
            map: narrow(map?)?,
            cell: (narrow(x?)?, narrow(y?)?),
            to_map: narrow(to_map?)?,
            to_cell: match to_cell? {
                Some((x, y)) => Some((narrow(x)?, narrow(y)?)),
                None => None,
            },
            kind: i8::try_from(kind?).ok()?,
            disabled: disabled?,
        })
    })();
    match built {
        Some(portal) if errors.is_empty() => Ok(portal),
        _ => Err(errors),
    }
}

/// A decimal integer with an optional sign, as the reference server's YAML reader takes into an integer field.
fn integer(text: &str) -> Option<i64> {
    let digits = text.strip_prefix(['-', '+']).unwrap_or(text);
    if digits.is_empty() || !digits.bytes().all(|byte| byte.is_ascii_digit()) {
        return None;
    }
    text.parse().ok()
}

/// `true` or `false` in any case.
fn boolean(text: &str) -> Option<bool> {
    if text.eq_ignore_ascii_case("true") {
        Some(true)
    } else if text.eq_ignore_ascii_case("false") {
        Some(false)
    } else {
        None
    }
}

/// The portal document file (`portals/imported.toml`) of converted portals.
#[must_use]
pub fn to_toml(converted: &Converted) -> String {
    let mut out = String::from(
        "# Converted once by `importer portals` from the reference server's portal files (decision D21).\n\
         # Edited by hand from then on: keep every portal's ID, give a new portal the next free one.\n",
    );
    for portal in &converted.portals {
        // Writing into a `String` cannot fail.
        let _ = write!(
            out,
            "\n# {}:{}\n[[portal]]\nid = {}\nmap = {}\nx = {}\ny = {}\nto_map = {}\n",
            portal.file.escape_debug(),
            portal.line,
            portal.id,
            portal.map,
            portal.cell.0,
            portal.cell.1,
            portal.to_map
        );
        if let Some((x, y)) = portal.to_cell {
            let _ = write!(out, "to_x = {x}\nto_y = {y}\n");
        }
        let _ = writeln!(out, "type = {}", portal.kind);
        if portal.disabled {
            out.push_str("disabled = true\n");
        }
    }
    out
}
