//! A map's walking grid, as the client stores it (`docs/spec/world/maps.md` §1).
//!
//! The bytes of a grid file are the bytes of the client's `NStcData.NOS` entry: width and height as signed 16-bit
//! little-endian numbers, then one byte of [`CellFlags`] per cell, row after row. One [`Grid`] is shared by every map
//! that uses it and by every running copy of those maps.

mod text;

pub use text::TextGridError;

use crate::digest::fnv1a;
use core::fmt;
use std::sync::Arc;

/// A cell's coordinates on a grid: `x` counts columns from the left, `y` rows from the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CellPos {
    /// The column.
    pub x: u16,
    /// The row.
    pub y: u16,
}

impl CellPos {
    /// The cell at column `x`, row `y`.
    #[must_use]
    pub const fn new(x: u16, y: u16) -> Self {
        Self { x, y }
    }
}

impl fmt::Display for CellPos {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({}, {})", self.x, self.y)
    }
}

/// The flag byte of one cell.
///
/// Source: reference server, map cell flags of its path finding helper (the client's meaning of the bits). Bits 6 and
/// 7 are not named anywhere; they are kept as they are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct CellFlags(u8);

impl CellFlags {
    /// Bit 0: nothing walks on the cell.
    pub const NOT_WALKABLE: u8 = 0x01;
    /// Bit 1: attacks do not pass through the cell.
    pub const BLOCKS_ATTACKS: u8 = 0x02;
    /// Bit 2: set in the client's data, meaning unknown.
    pub const UNKNOWN: u8 = 0x04;
    /// Bit 3: monsters do not aggro a player on the cell.
    pub const NO_MONSTER_AGGRO: u8 = 0x08;
    /// Bit 4: no player-versus-player fighting on the cell.
    pub const NO_PVP: u8 = 0x10;
    /// Bit 5: a mate doll zone.
    pub const MATE_DOLL: u8 = 0x20;

    /// The flags of a cell byte.
    #[must_use]
    pub const fn new(bits: u8) -> Self {
        Self(bits)
    }

    /// The byte.
    #[must_use]
    pub const fn bits(self) -> u8 {
        self.0
    }

    /// Whether a player may stand on the cell: bit 0 clear.
    #[must_use]
    pub const fn is_walkable(self) -> bool {
        self.0 & Self::NOT_WALKABLE == 0
    }

    /// Whether attacks pass through the cell: bit 1 clear.
    #[must_use]
    pub const fn lets_attacks_through(self) -> bool {
        self.0 & Self::BLOCKS_ATTACKS == 0
    }

    /// Whether monsters may aggro a player on the cell: bit 3 clear.
    #[must_use]
    pub const fn allows_monster_aggro(self) -> bool {
        self.0 & Self::NO_MONSTER_AGGRO == 0
    }

    /// Whether players may fight each other on the cell: bit 4 clear.
    #[must_use]
    pub const fn allows_pvp(self) -> bool {
        self.0 & Self::NO_PVP == 0
    }

    /// Whether the cell is in a mate doll zone: bit 5 set.
    #[must_use]
    pub const fn is_mate_doll_zone(self) -> bool {
        self.0 & Self::MATE_DOLL != 0
    }
}

/// Why bytes are not a grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GridError {
    /// Fewer than the 4 bytes of the width and height.
    TooShort {
        /// The bytes there are.
        len: usize,
    },
    /// The width or the height is not above zero.
    NotPositive {
        /// The width read.
        width: i16,
        /// The height read.
        height: i16,
    },
    /// The cells after the header are not width times height bytes.
    WrongLength {
        /// The width read.
        width: u16,
        /// The height read.
        height: u16,
        /// The cell bytes there are.
        cells: usize,
    },
}

impl fmt::Display for GridError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::TooShort { len } => {
                write!(
                    f,
                    "a grid starts with its width and height (4 bytes); there are {len} bytes"
                )
            }
            Self::NotPositive { width, height } => {
                write!(f, "a grid of {width} by {height} cells: both must be above zero")
            }
            Self::WrongLength { width, height, cells } => write!(
                f,
                "a grid of {width} by {height} cells needs {} cell bytes after its header; there are {cells}",
                usize::from(width) * usize::from(height)
            ),
        }
    }
}

impl std::error::Error for GridError {}

/// A map's walking grid: its size and one [`CellFlags`] byte per cell. Immutable once made.
///
/// It holds the bytes of its grid file (the header, then the cells) in an `Arc`: a grid read from a content source
/// shares that file's bytes, so the cells of a client map are in memory once, however many maps and content versions
/// use them (`docs/spec/content/reload.md` §1). Its digest is computed once, when it is made.
///
/// When it is made it also counts, row by row, its walkable cells and its open ones (walkable with their eight
/// neighbours): a random draw of either ([`Grid::nth_walkable`], [`Grid::nth_open`]) then reads one row, and a grid
/// without any is known at once (council P3A: a reload that blocks a large map under many players stays cheap).
///
/// Not `Clone`: maps share one grid through an `Arc`.
#[derive(Debug)]
pub struct Grid {
    width: u16,
    height: u16,
    /// The grid file: [`Grid::HEADER_LEN`] bytes of width and height, then `width * height` cell bytes, row after row.
    file: Arc<[u8]>,
    /// FNV-1a of `file` ([`Grid::digest`]).
    digest: u64,
    /// The walkable cells of each row (a row has at most `i16::MAX` cells).
    walkable_rows: Box<[u16]>,
    /// The open cells of each row ([`Grid::is_open`]).
    open_rows: Box<[u16]>,
    /// The walkable cells of the grid.
    walkable: u32,
    /// The open cells of the grid.
    open: u32,
}

impl PartialEq for Grid {
    /// The same size and cells, whether or not the bytes are shared.
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.file, &other.file) || (self.digest == other.digest && self.file == other.file)
    }
}

impl Eq for Grid {}

impl Grid {
    /// The bytes of the width and height before the cells.
    pub const HEADER_LEN: usize = 4;

    /// Reads the bytes of a grid file (the client's form), copying them.
    ///
    /// # Errors
    ///
    /// [`GridError`] when the header is missing, a side is not above zero, or the cells do not match the header.
    pub fn parse(bytes: &[u8]) -> Result<Self, GridError> {
        Self::from_file(Arc::from(bytes))
    }

    /// Reads the bytes of a grid file, keeping them: the grid shares `file` with whoever else holds it.
    ///
    /// # Errors
    ///
    /// As [`Grid::parse`].
    pub fn from_file(file: Arc<[u8]>) -> Result<Self, GridError> {
        let [w0, w1, h0, h1, cells @ ..] = &*file else {
            return Err(GridError::TooShort { len: file.len() });
        };
        let (width, height) = (i16::from_le_bytes([*w0, *w1]), i16::from_le_bytes([*h0, *h1]));
        let (Ok(width @ 1..), Ok(height @ 1..)) = (u16::try_from(width), u16::try_from(height)) else {
            return Err(GridError::NotPositive { width, height });
        };
        if cells.len() != usize::from(width) * usize::from(height) {
            return Err(GridError::WrongLength {
                width,
                height,
                cells: cells.len(),
            });
        }
        let digest = fnv1a(&file);
        let (walkable_rows, open_rows) = count_rows(width, cells);
        let total = |rows: &[u16]| rows.iter().map(|&count| u32::from(count)).sum();
        Ok(Self {
            width,
            height,
            digest,
            walkable: total(&walkable_rows),
            open: total(&open_rows),
            walkable_rows,
            open_rows,
            file,
        })
    }

    /// A grid of `width` by `height` cells, row after row.
    ///
    /// # Errors
    ///
    /// [`GridError::NotPositive`] when a side is zero or above `i16::MAX` (the file stores signed sides),
    /// [`GridError::WrongLength`] when `cells` is not `width * height` bytes.
    pub fn from_cells(width: u16, height: u16, cells: Box<[u8]>) -> Result<Self, GridError> {
        let signed = |side: u16| i16::try_from(side).unwrap_or(i16::MIN);
        if width == 0 || height == 0 || signed(width) < 0 || signed(height) < 0 {
            return Err(GridError::NotPositive {
                width: signed(width),
                height: signed(height),
            });
        }
        if cells.len() != usize::from(width) * usize::from(height) {
            return Err(GridError::WrongLength {
                width,
                height,
                cells: cells.len(),
            });
        }
        let mut file = Vec::with_capacity(Self::HEADER_LEN + cells.len());
        // Both sides are at most `i16::MAX` (checked above), so their unsigned bytes are the signed ones.
        file.extend_from_slice(&width.to_le_bytes());
        file.extend_from_slice(&height.to_le_bytes());
        file.extend_from_slice(&cells);
        Self::from_file(file.into())
    }

    /// The grid drawn as text: `.` a walkable cell, `#` a blocked one (bit 0 set), one line per row
    /// (`docs/spec/content/format.md`, "Grid drawings").
    ///
    /// # Errors
    ///
    /// [`TextGridError`] when the drawing is empty, its rows differ in length, it has another character, or it is
    /// larger than a grid file can describe.
    pub fn from_text(text: &str) -> Result<Self, TextGridError> {
        text::parse(text)
    }

    /// The columns.
    #[must_use]
    pub const fn width(&self) -> u16 {
        self.width
    }

    /// The rows.
    #[must_use]
    pub const fn height(&self) -> u16 {
        self.height
    }

    /// Every cell byte, row after row.
    #[must_use]
    pub fn cells(&self) -> &[u8] {
        self.file.get(Self::HEADER_LEN..).unwrap_or_default()
    }

    /// The flags of a cell; none outside the grid.
    #[must_use]
    pub fn cell(&self, pos: CellPos) -> Option<CellFlags> {
        if pos.x >= self.width || pos.y >= self.height {
            return None;
        }
        let index = Self::HEADER_LEN + usize::from(pos.y) * usize::from(self.width) + usize::from(pos.x);
        self.file.get(index).copied().map(CellFlags::new)
    }

    /// Whether a player may stand on a cell: inside the grid and walkable. Source: reference server, path finding
    /// helper's walkability check (outside the grid is not walkable).
    #[must_use]
    pub fn is_walkable(&self, pos: CellPos) -> bool {
        self.cell(pos).is_some_and(CellFlags::is_walkable)
    }

    /// Whether a player may stand on a cell with room around it: the cell and its eight neighbours are walkable cells
    /// of the grid (a cell outside the grid counts as blocked).
    ///
    /// Source: reference server, a map's random position (it draws among the cells it can "walk around").
    #[must_use]
    pub fn is_open(&self, pos: CellPos) -> bool {
        let (Some(left), Some(top)) = (pos.x.checked_sub(1), pos.y.checked_sub(1)) else {
            return false;
        };
        if pos.x >= self.width.saturating_sub(1) || pos.y >= self.height.saturating_sub(1) {
            return false;
        }
        (0..3).all(|dy| (0..3).all(|dx| self.is_walkable(CellPos::new(left + dx, top + dy))))
    }

    /// How many cells are walkable.
    #[must_use]
    pub const fn walkable_cells(&self) -> u32 {
        self.walkable
    }

    /// How many cells are open ([`Grid::is_open`]).
    #[must_use]
    pub const fn open_cells(&self) -> u32 {
        self.open
    }

    /// The walkable cell numbered `n` from 0, row after row; none from [`Grid::walkable_cells`] on. Reads one row's
    /// cells after adding up the rows' counts.
    #[must_use]
    pub fn nth_walkable(&self, n: u32) -> Option<CellPos> {
        self.nth(&self.walkable_rows, n, |pos| self.is_walkable(pos))
    }

    /// The open cell numbered `n` from 0, row after row ([`Grid::is_open`]); none from [`Grid::open_cells`] on.
    #[must_use]
    pub fn nth_open(&self, n: u32) -> Option<CellPos> {
        self.nth(&self.open_rows, n, |pos| self.is_open(pos))
    }

    /// The cell numbered `n` among those `counted` per row, which `is` tells.
    fn nth(&self, counted: &[u16], mut n: u32, is: impl Fn(CellPos) -> bool) -> Option<CellPos> {
        let mut found = None;
        for (y, &count) in counted.iter().enumerate() {
            if n < u32::from(count) {
                found = Some(u16::try_from(y).ok()?);
                break;
            }
            n -= u32::from(count);
        }
        let y = found?;
        (0..self.width)
            .map(|x| CellPos::new(x, y))
            .filter(|&pos| is(pos))
            .nth(usize::try_from(n).ok()?)
    }

    /// The bytes of the grid file: the header, then the cells.
    #[must_use]
    pub fn file(&self) -> &[u8] {
        &self.file
    }

    /// A copy of the bytes of the grid file.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        self.file.to_vec()
    }

    /// The FNV-1a hash of the grid file, computed once when the grid was made: part of the content digest
    /// (`docs/spec/content/reload.md` §1).
    #[must_use]
    pub const fn digest(&self) -> u64 {
        self.digest
    }

    /// Whether two grids hold the same bytes in memory (not only equal ones).
    #[must_use]
    pub fn shares_file_with(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.file, &other.file)
    }

    /// The bytes of cells this grid holds on the heap, for the memory budgets (plan §11).
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.cells().len()
    }

    /// The bytes of its per-row counts ([`Grid::nth_walkable`]): two numbers per row.
    #[must_use]
    pub fn index_bytes(&self) -> usize {
        size_of_val(&*self.walkable_rows) + size_of_val(&*self.open_rows)
    }
}

/// The walkable and the open cells of each row of `cells` (rows of `width` cells). This runs over every grid of a
/// content version when it is made (`content_load_full_ms`), so it counts bytes as they are, without branches, in
/// loops the compiler vectorises ([`clear_cells`]). A row's open cells: the bytes of the rows above, at and below it
/// OR-ed column by column (bit 0 clear where the three cells are walkable), then each column OR-ed with its left and
/// right neighbours. The first and last rows and columns have no open cell (a cell outside the grid counts as blocked).
fn count_rows(width: u16, cells: &[u8]) -> (Box<[u16]>, Box<[u16]>) {
    let width = usize::from(width).max(1);
    // A row has at most `i16::MAX` cells.
    let count = |n: u32| u16::try_from(n).unwrap_or(u16::MAX);
    let rows: Vec<&[u8]> = cells.chunks_exact(width).collect();
    let walkable_rows = rows.iter().map(|row| count(clear_cells(row))).collect();
    let mut open_rows = vec![0; rows.len()].into_boxed_slice();
    let mut columns = vec![0_u8; width];
    let mut around = vec![0_u8; width.saturating_sub(2)];
    for (open, three) in open_rows.iter_mut().skip(1).zip(rows.windows(3)) {
        let [above, here, below] = three else {
            continue;
        };
        for (column, ((&a, &h), &b)) in columns.iter_mut().zip(above.iter().zip(*here).zip(*below)) {
            *column = a | h | b;
        }
        let middle = columns.get(1..).unwrap_or_default();
        let right = columns.get(2..).unwrap_or_default();
        for (cell, ((&l, &m), &r)) in around.iter_mut().zip(columns.iter().zip(middle).zip(right)) {
            *cell = l | m | r;
        }
        *open = count(clear_cells(&around));
    }
    (walkable_rows, open_rows)
}

/// How many of `bytes` have bit 0 ([`CellFlags::NOT_WALKABLE`]) clear: summed in bytes, 255 at a time, so the sum
/// vectorises at full width.
fn clear_cells(bytes: &[u8]) -> u32 {
    bytes
        .chunks(usize::from(u8::MAX))
        .map(|chunk| {
            u32::from(
                chunk
                    .iter()
                    .fold(0_u8, |n, &byte| n.wrapping_add(!byte & CellFlags::NOT_WALKABLE)),
            )
        })
        .sum()
}
