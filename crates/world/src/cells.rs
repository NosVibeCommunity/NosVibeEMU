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
/// bounded: after [`RANDOM_TRIES`] blocked cells one of the walkable cells is drawn by number
/// ([`Grid::nth_walkable`]: one row read), so it always ends, a grid with few walkable cells still gives an answer,
/// and a grid with none answers at once.
pub fn random_walkable_cell(grid: &Grid, rng: &mut Rng) -> Option<CellPos> {
    let walkable = grid.walkable_cells();
    if walkable == 0 {
        return None;
    }
    let (width, height) = (grid.width(), grid.height());
    for _ in 0..RANDOM_TRIES {
        let cell = CellPos::new(draw(rng, width), draw(rng, height));
        if grid.is_walkable(cell) {
            return Some(cell);
        }
    }
    grid.nth_walkable(draw_below(rng, walkable))
}

/// A random position of `grid` for a character to stand on: a cell whose whole 3×3 neighbourhood is walkable (a cell
/// outside the grid counts as blocked, [`Grid::is_open`]), so it does not land in a gap between walls; any walkable
/// cell when no cell has that room; `None` when the grid has no walkable cell.
///
/// Source: reference server, a map's random position (it draws among the cells it can "walk around": the cell and
/// its eight neighbours walkable). Its map with no such cell has no answer (its draw fails); the fallback to
/// [`random_walkable_cell`] is ours, so a cramped map still places a character. Bounded like
/// [`random_walkable_cell`]: [`RANDOM_TRIES`] draws, then an open cell drawn by number ([`Grid::nth_open`]); a grid
/// with no open cell goes to the walkable ones at once.
pub fn random_open_cell(grid: &Grid, rng: &mut Rng) -> Option<CellPos> {
    let open = grid.open_cells();
    if open == 0 {
        return random_walkable_cell(grid, rng);
    }
    let (width, height) = (grid.width(), grid.height());
    for _ in 0..RANDOM_TRIES {
        let cell = CellPos::new(draw(rng, width), draw(rng, height));
        if grid.is_open(cell) {
            return Some(cell);
        }
    }
    grid.nth_open(draw_below(rng, open))
}

/// The first position of `grid` for a character to stand on, without a draw: its first open cell ([`Grid::is_open`]),
/// row after row, else its first walkable cell; `None` when it has none. One row read after the rows' counts.
///
/// Source: here (council P3B r2, W4): a save cannot draw from the shard's generator (a save must not change what the
/// world does next), so where the reconcile would draw a random position, a save takes this one.
#[must_use]
pub fn first_open_cell(grid: &Grid) -> Option<CellPos> {
    grid.nth_open(0).or_else(|| grid.nth_walkable(0))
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
///
/// Bounded: a grid with no walkable cell answers at once (its count is kept with it, [`Grid::walkable_cells`]), the
/// nearest cell reads at most `(2 * LANDING_RADIUS + 1)²` cells and the random one a row; so a reload that blocks a
/// whole map under many players costs little per player (council P3A).
pub fn landing_cell(grid: &Grid, from: CellPos, rng: &mut Rng) -> Option<CellPos> {
    if grid.walkable_cells() == 0 {
        return None;
    }
    nearest_walkable_cell(grid, from, LANDING_RADIUS).or_else(|| random_open_cell(grid, rng))
}

/// A number below `bound`, as a coordinate.
fn draw(rng: &mut Rng, bound: u16) -> u16 {
    u16::try_from(rng.below(u64::from(bound))).unwrap_or(0)
}

/// A number below `bound` (above zero).
fn draw_below(rng: &mut Rng, bound: u32) -> u32 {
    u32::try_from(rng.below(u64::from(bound))).unwrap_or(0)
}
