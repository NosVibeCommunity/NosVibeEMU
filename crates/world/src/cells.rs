//! Choosing cells of a grid.

use crate::rng::Rng;
use content::{CellPos, Grid};

/// How many cells are drawn at random before the search walks the grid from a random cell.
const RANDOM_TRIES: u32 = 64;

/// How far [`landing_cell`] looks for the nearest walkable cell, in steps (a step goes to any of the eight
/// neighbours), before it draws a random one.
///
/// Source: here (`docs/plan/phase-3.md`, "Every kind and what a reload does to it"): far enough to stay in the same
/// part of the map, small enough that the search stays a few thousand cell reads.
pub const LANDING_RADIUS: u16 = 32;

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

/// The walkable cell of `grid` nearest to `from`, at most `max` steps away (a step goes to any of the eight
/// neighbours, so the distance is the larger of the column and row differences): `from` itself when it is walkable,
/// `None` when no walkable cell is that close. `from` may lie outside the grid (a grid that shrank).
///
/// The search goes breadth-first over the cells, walls included, ring after ring of growing distance; among the cells
/// of the first ring that has a walkable one, the closest in straight line wins, then the one of the lower row, then
/// of the lower column. Deterministic, allocation-free, and bounded: at most `(2 * max + 1)²` cells are read.
///
/// Source: here (`docs/plan/phase-3.md`, D41): a player whose cell a reload blocked is put on the nearest walkable
/// cell, not anywhere on the map. Walls are crossed on purpose: a player never walks there, it is put there.
#[must_use]
pub fn nearest_walkable_cell(grid: &Grid, from: CellPos, max: u16) -> Option<CellPos> {
    // In `i64`: a squared distance of two `u16` differences does not fit an `i32`.
    let (fx, fy) = (i64::from(from.x), i64::from(from.y));
    let (width, height) = (i64::from(grid.width()), i64::from(grid.height()));
    for ring in 0..=i64::from(max) {
        // (squared straight-line distance, cell); cells are read row by row, column by column, so the first of two at
        // the same distance is the one of the lower row, then column.
        let mut best: Option<(i64, CellPos)> = None;
        // Only the ring's rows and columns inside the grid: a cell outside it is not walkable.
        let (left, right) = ((-ring).max(-fx), ring.min(width - 1 - fx));
        for dy in (-ring).max(-fy)..=ring.min(height - 1 - fy) {
            // On the ring's top and bottom rows every column; on the rows between, only the two edge columns.
            let (step, first) = if dy.abs() == ring {
                (1, left)
            } else {
                (2 * ring, if left > -ring { ring } else { -ring })
            };
            let mut dx = first;
            while dx <= right {
                if let (Ok(x), Ok(y)) = (u16::try_from(fx + dx), u16::try_from(fy + dy)) {
                    let cell = CellPos::new(x, y);
                    let distance = dx * dx + dy * dy;
                    if best.is_none_or(|(nearest, _)| distance < nearest) && grid.is_walkable(cell) {
                        best = Some((distance, cell));
                    }
                }
                dx += step;
            }
        }
        if let Some((_, cell)) = best {
            return Some(cell);
        }
    }
    None
}

/// Where a player is put when the grid under it changed: its cell when it is still walkable, else the nearest walkable
/// cell at most [`LANDING_RADIUS`] steps away ([`nearest_walkable_cell`]), else a random position of the map
/// ([`random_open_cell`]); `None` when the grid has no walkable cell (the caller then uses the safe place).
///
/// Source: here (`docs/plan/phase-3.md`, D41: the grid reconciler and the map change to a player's own map share it).
/// `rng` is drawn from only when no cell is near enough.
pub fn landing_cell(grid: &Grid, from: CellPos, rng: &mut Rng) -> Option<CellPos> {
    nearest_walkable_cell(grid, from, LANDING_RADIUS).or_else(|| random_open_cell(grid, rng))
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
