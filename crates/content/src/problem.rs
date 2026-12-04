//! What is wrong with content: every [`Problem`] has a place (file, line, field) and a [`Reason`].

use crate::grid::{CellPos, GridError};
use crate::kinds::format::FORMAT;
use crate::reload::ContentKind;
use core::fmt;
use ids::MapId;
use std::io;
use std::path::PathBuf;

/// Where a problem is: the file, the line when known, the field when one is to blame.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Location {
    /// The file, relative to the content root.
    pub file: PathBuf,
    /// The line, from 1.
    pub line: Option<usize>,
    /// The field, as written in the document (`to_x`, `start.map`).
    pub field: Option<&'static str>,
}

impl Location {
    /// A whole file.
    #[must_use]
    pub fn file(file: impl Into<PathBuf>) -> Self {
        Self {
            file: file.into(),
            line: None,
            field: None,
        }
    }

    /// A line of a file.
    #[must_use]
    pub fn line(file: impl Into<PathBuf>, line: Option<usize>) -> Self {
        Self {
            file: file.into(),
            line,
            field: None,
        }
    }

    /// The same place, narrowed to a field.
    #[must_use]
    pub fn field(&self, field: &'static str) -> Self {
        Self {
            field: Some(field),
            ..self.clone()
        }
    }
}

impl fmt::Display for Location {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.file.display())?;
        if let Some(line) = self.line {
            write!(f, ":{line}")?;
        }
        if let Some(field) = self.field {
            write!(f, " ({field})")?;
        }
        Ok(())
    }
}

/// Why content is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reason {
    /// The file or folder could not be read (`InvalidData`: a document that is not UTF-8).
    Read(io::ErrorKind),
    /// `content.toml` is missing, or names another format than the one this server reads: nothing else is checked,
    /// since the files may follow another format.
    Format {
        /// The number it names, if any.
        found: Option<i64>,
    },
    /// A path of a change set that is not a relative path inside the content folder.
    BadPath,
    /// The document is not valid TOML for its kind (a wrong type, a missing or unknown field). The text is the
    /// parser's.
    Syntax(String),
    /// A file in a content folder that is not of the folder's kind (a wrong extension, a grid not named by a map
    /// number).
    UnexpectedFile,
    /// The content has no world settings (`world.toml`).
    MissingWorld,
    /// A second definition with an ID already taken.
    Duplicate {
        /// The kind.
        kind: ContentKind,
        /// The ID's number.
        id: u32,
    },
    /// No grid file for the client map a map uses.
    MissingGrid(MapId),
    /// The grid file is not a grid.
    Grid(GridError),
    /// A reference to a map the content does not define.
    UnknownMap(MapId),
    /// A cell outside its map's grid.
    OutsideGrid {
        /// The map.
        map: MapId,
        /// The cell.
        cell: CellPos,
    },
    /// A cell a player must stand on is blocked.
    NotWalkable {
        /// The map.
        map: MapId,
        /// The cell.
        cell: CellPos,
    },
    /// A portal destination with one coordinate: both, or neither for a random cell.
    HalfDestination,
    /// A value that must be above zero is zero.
    Zero,
    /// The start or the safe place is on a map without the `base` flag, where positions are not saved: a character
    /// put there would come back to its previous saved place, or a new one would never be saved.
    NotBase(MapId),
    /// A map linked to itself.
    LinkedToItself,
    /// A map links to another that does not link back to it: a link is mutual.
    LinkNotMutual {
        /// The map that links.
        map: MapId,
        /// The map it names.
        linked: MapId,
    },
    /// A linked map without the `base` flag: only base maps' players hear each other.
    LinkedNotBase(MapId),
}

impl fmt::Display for Reason {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Read(kind) => write!(f, "cannot be read: {kind}"),
            Self::Format { found: Some(found) } => write!(
                f,
                "this server reads content format {FORMAT}; the content says format {found}"
            ),
            Self::Format { found: None } => write!(
                f,
                "this server reads content format {FORMAT}: the content needs content.toml with `format = {FORMAT}`"
            ),
            Self::BadPath => f.write_str("is not a relative path inside the content folder"),
            Self::Syntax(message) => write!(f, "{}", message.trim_end()),
            Self::UnexpectedFile => f.write_str("is not a file of this folder's kind"),
            Self::MissingWorld => f.write_str("the content has no world settings (world.toml)"),
            Self::Duplicate { kind, id } => write!(f, "{} {id} is defined twice", kind.name()),
            Self::MissingGrid(map) => write!(f, "there is no grid for client map {map} (grids/{map}.bin)"),
            Self::Grid(error) => write!(f, "{error}"),
            Self::UnknownMap(map) => write!(f, "there is no map {map}"),
            Self::OutsideGrid { map, cell } => write!(f, "cell {cell} is outside the grid of map {map}"),
            Self::NotWalkable { map, cell } => write!(f, "cell {cell} of map {map} is not walkable"),
            Self::HalfDestination => {
                f.write_str("a destination has both to_x and to_y, or neither (a random walkable cell)")
            }
            Self::Zero => f.write_str("must be above zero"),
            Self::NotBase(map) => write!(
                f,
                "map {map} is not a base map (flag `base`): positions there are not saved"
            ),
            Self::LinkedToItself => f.write_str("a map cannot be linked to itself"),
            Self::LinkNotMutual { map, linked } => {
                write!(f, "map {map} is linked to map {linked}, which does not link back to it")
            }
            Self::LinkedNotBase(map) => write!(
                f,
                "map {map} is not a base map (flag `base`): only base maps are linked"
            ),
        }
    }
}

/// One thing wrong with content.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Problem {
    /// Where.
    pub location: Location,
    /// Why.
    pub reason: Reason,
}

impl Problem {
    /// A problem at a place.
    #[must_use]
    pub fn new(location: Location, reason: Reason) -> Self {
        Self { location, reason }
    }
}

impl fmt::Display for Problem {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.location, self.reason)
    }
}

/// Content that was refused, with every problem found (not only the first): those of reading the files (the format
/// first, alone when it is wrong; then the world settings, maps, portals and grids, each in path order), then those of
/// maps, portals and the world settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refused {
    problems: Vec<Problem>,
}

impl Refused {
    /// Refused for these problems; there is at least one.
    pub(crate) fn new(problems: Vec<Problem>) -> Self {
        debug_assert!(!problems.is_empty());
        Self { problems }
    }

    /// Every problem.
    #[must_use]
    pub fn problems(&self) -> &[Problem] {
        &self.problems
    }
}

impl fmt::Display for Refused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let count = self.problems.len();
        let plural = if count == 1 { "" } else { "s" };
        write!(f, "the content is refused ({count} problem{plural}):")?;
        for problem in &self.problems {
            write!(f, "\n  {problem}")?;
        }
        Ok(())
    }
}

impl std::error::Error for Refused {}
