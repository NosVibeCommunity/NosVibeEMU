//! A map's walking grid, as the client stores it (`docs/spec/world/maps.md` §1).
//!
//! The bytes of a grid file are the bytes of the client's `NStcData.NOS` entry: width and height as signed 16-bit
//! little-endian numbers, then one byte of [`CellFlags`] per cell, row after row. One [`Grid`] is shared by every map
//! that uses it and by every running copy of those maps.

mod text;

pub use text::TextGridError;

use core::fmt;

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
/// Not `Clone`: maps share one grid through an `Arc`.
#[derive(Debug, PartialEq, Eq)]
pub struct Grid {
    width: u16,
    height: u16,
    /// Row after row, `width * height` bytes.
    cells: Box<[u8]>,
}

impl Grid {
    /// The bytes of the width and height before the cells.
    pub const HEADER_LEN: usize = 4;

    /// Reads the bytes of a grid file (the client's form).
    ///
    /// # Errors
    ///
    /// [`GridError`] when the header is missing, a side is not above zero, or the cells do not match the header.
    pub fn parse(bytes: &[u8]) -> Result<Self, GridError> {
        let [w0, w1, h0, h1, cells @ ..] = bytes else {
            return Err(GridError::TooShort { len: bytes.len() });
        };
        let (width, height) = (i16::from_le_bytes([*w0, *w1]), i16::from_le_bytes([*h0, *h1]));
        let (Ok(width @ 1..), Ok(height @ 1..)) = (u16::try_from(width), u16::try_from(height)) else {
            return Err(GridError::NotPositive { width, height });
        };
        Self::from_cells(width, height, cells.into())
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
        Ok(Self { width, height, cells })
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
        &self.cells
    }

    /// The flags of a cell; none outside the grid.
    #[must_use]
    pub fn cell(&self, pos: CellPos) -> Option<CellFlags> {
        if pos.x >= self.width || pos.y >= self.height {
            return None;
        }
        let index = usize::from(pos.y) * usize::from(self.width) + usize::from(pos.x);
        self.cells.get(index).copied().map(CellFlags::new)
    }

    /// Whether a player may stand on a cell: inside the grid and walkable. Source: reference server, path finding
    /// helper's walkability check (outside the grid is not walkable).
    #[must_use]
    pub fn is_walkable(&self, pos: CellPos) -> bool {
        self.cell(pos).is_some_and(CellFlags::is_walkable)
    }

    /// The bytes of the grid file: the header, then the cells.
    #[must_use]
    pub fn to_bytes(&self) -> Vec<u8> {
        let mut bytes = Vec::with_capacity(Self::HEADER_LEN + self.cells.len());
        // Both sides are at most `i16::MAX` (checked when made), so their unsigned bytes are the signed ones.
        bytes.extend_from_slice(&self.width.to_le_bytes());
        bytes.extend_from_slice(&self.height.to_le_bytes());
        bytes.extend_from_slice(&self.cells);
        bytes
    }

    /// The bytes this grid holds on the heap, for the memory budgets (plan §11).
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.cells.len()
    }
}
