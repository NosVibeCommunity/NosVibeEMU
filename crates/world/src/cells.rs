//! Choosing cells of a grid.

use crate::rng::Rng;
use content::{CellPos, Grid};

/// How many cells are drawn at random before the search walks the grid from a random cell.
const RANDOM_TRIES: u32 = 64;

/// A random walkable cell of `grid`, or `None` when it has none.
///
/// Source: reference server, a map's random position (it draws cells until one is walkable). Here the draws are
/// bounded: after [`RANDOM_TRIES`] blocked cells the search walks the grid row by row from a random cell, so it always
/// ends, and a grid with few walkable cells still gives an answer.
pub fn random_walkable_cell(grid: &Grid, rng: &mut Rng) -> Option<CellPos> {
    let (width, height) = (grid.width(), grid.height());
    for _ in 0..RANDOM_TRIES {
        let cell = CellPos::new(draw(rng, width), draw(rng, height));
        if grid.is_walkable(cell) {
            return Some(cell);
        }
    }
    let cells = u64::from(width) * u64::from(height);
    let start = rng.below(cells);
    (0..cells)
        .map(|offset| (start + offset) % cells)
        .map(|index| cell_at(index, width))
        .find(|&cell| grid.is_walkable(cell))
}

/// A random position of `grid` for a character to stand on: a cell whose whole 3×3 neighbourhood is walkable (a cell
/// outside the grid counts as blocked), so it does not land in a gap between walls; any walkable cell when no cell has
/// that room; `None` when the grid has no walkable cell.
///
/// Source: reference server, a map's random position (it draws among the cells it can "walk around": the cell and
/// its eight neighbours walkable). Its map with no such cell has no answer (its draw fails); the fallback to
/// [`random_walkable_cell`] is ours, so a cramped map still places a character. Bounded like
/// [`random_walkable_cell`]: [`RANDOM_TRIES`] draws, then a walk of the grid from a random cell.
pub fn random_open_cell(grid: &Grid, rng: &mut Rng) -> Option<CellPos> {
    let (width, height) = (grid.width(), grid.height());
    for _ in 0..RANDOM_TRIES {
        let cell = CellPos::new(draw(rng, width), draw(rng, height));
        if is_open(grid, cell) {
            return Some(cell);
        }
    }
    let cells = u64::from(width) * u64::from(height);
    let start = rng.below(cells.max(1));
    (0..cells)
        .map(|offset| (start + offset) % cells)
        .map(|index| cell_at(index, width))
        .find(|&cell| is_open(grid, cell))
        .or_else(|| random_walkable_cell(grid, rng))
}

/// Whether `cell` and its eight neighbours are walkable cells of `grid`.
fn is_open(grid: &Grid, cell: CellPos) -> bool {
    let (Some(left), Some(top)) = (cell.x.checked_sub(1), cell.y.checked_sub(1)) else {
        return false;
    };
    if cell.x.checked_add(1).is_none() || cell.y.checked_add(1).is_none() {
        return false;
    }
    (0..3).all(|dy| (0..3).all(|dx| grid.is_walkable(CellPos::new(left + dx, top + dy))))
}

/// A number below `bound`, as a coordinate.
fn draw(rng: &mut Rng, bound: u16) -> u16 {
    u16::try_from(rng.below(u64::from(bound))).unwrap_or(0)
}

/// The cell of a row-major index.
fn cell_at(index: u64, width: u16) -> CellPos {
    let width = u64::from(width.max(1));
    let x = u16::try_from(index % width).unwrap_or(0);
    let y = u16::try_from(index / width).unwrap_or(0);
    CellPos::new(x, y)
}
