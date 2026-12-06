//! Grid drawings: the synthetic content's maps drawn as text, so a test author can read and change them.

use super::{CellFlags, Grid};
use core::fmt;

/// The character of a walkable cell (byte `0x00`).
const WALKABLE: char = '.';
/// The character of a blocked cell (byte `0x01`).
const BLOCKED: char = '#';

/// Why a drawing is not a grid. Lines and columns count from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextGridError {
    /// No row.
    Empty,
    /// A row's length differs from the first row's.
    Ragged {
        /// The row's line.
        line: usize,
        /// The first row's length.
        expected: usize,
        /// This row's length.
        found: usize,
    },
    /// A character other than `.` and `#`.
    UnknownCell {
        /// Its line.
        line: usize,
        /// Its column.
        column: usize,
        /// The character.
        found: char,
    },
    /// More than `i16::MAX` rows or columns.
    TooLarge,
}

impl fmt::Display for TextGridError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Empty => f.write_str("the drawing has no row"),
            Self::Ragged { line, expected, found } => {
                write!(f, "line {line} has {found} cells; the first row has {expected}")
            }
            Self::UnknownCell { line, column, found } => {
                write!(
                    f,
                    "line {line}, column {column}: {found:?} is not a cell ('{WALKABLE}' or '{BLOCKED}')"
                )
            }
            Self::TooLarge => write!(f, "a grid has at most {} rows and columns", i16::MAX),
        }
    }
}

impl std::error::Error for TextGridError {}

/// The grid of a drawing: one line per row; a last line end is optional, `\r\n` line ends are taken.
pub(super) fn parse(text: &str) -> Result<Grid, TextGridError> {
    let mut width = None;
    let mut rows = 0usize;
    let mut cells = Vec::with_capacity(text.len());
    for (index, row) in text.lines().enumerate() {
        let line = index + 1;
        let before = cells.len();
        for (column, found) in row.chars().enumerate() {
            cells.push(match found {
                WALKABLE => 0,
                BLOCKED => CellFlags::NOT_WALKABLE,
                _ => {
                    return Err(TextGridError::UnknownCell {
                        line,
                        column: column + 1,
                        found,
                    });
                }
            });
        }
        let found = cells.len() - before;
        match width {
            None => width = Some(found),
            Some(expected) if expected != found => return Err(TextGridError::Ragged { line, expected, found }),
            Some(_) => {}
        }
        rows += 1;
    }
    let width = width.filter(|&width| width > 0).ok_or(TextGridError::Empty)?;
    let side = |n: usize| {
        u16::try_from(n)
            .ok()
            .filter(|&n| i16::try_from(n).is_ok())
            .ok_or(TextGridError::TooLarge)
    };
    let (width, height) = (side(width)?, side(rows)?);
    // The sides are checked above and the cells are rows times width by construction.
    Grid::from_cells(width, height, cells.into_boxed_slice()).map_err(|_| TextGridError::TooLarge)
}
