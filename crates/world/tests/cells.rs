//! Cells of a grid: a random position needs room around it, as the reference server's does; the nearest walkable cell
//! and the landing cell of a player whose grid changed (`docs/plan/phase-3.md`, D41).

use content::{CellPos, Grid};
use world::{LANDING_RADIUS, Rng, landing_cell, nearest_walkable_cell, random_open_cell};

/// Whether every cell of the 3×3 square around `cell` is walkable (a cell outside the grid is not).
fn open(grid: &Grid, cell: CellPos) -> bool {
    (-1i32..=1).all(|dx| {
        (-1i32..=1).all(|dy| {
            let x = u16::try_from(i32::from(cell.x) + dx);
            let y = u16::try_from(i32::from(cell.y) + dy);
            matches!((x, y), (Ok(x), Ok(y)) if grid.is_walkable(CellPos::new(x, y)))
        })
    })
}

#[test]
fn a_random_position_has_its_whole_three_by_three_neighbourhood_walkable() {
    // Many isolated walkable cells and edge cells, one open room whose only open cell is (6, 2).
    let grid = Grid::from_text(
        ".#.#..#..\n\
         #.#.#...#\n\
         .#.#....#\n\
         #.#.#...#\n\
         .#.#.#.#.",
    )
    .unwrap();
    let mut seen = std::collections::BTreeSet::new();
    for seed in 0..500 {
        let cell = random_open_cell(&grid, &mut Rng::seeded(seed)).unwrap();
        assert!(open(&grid, cell), "seed {seed}: {cell:?}");
        seen.insert(cell);
    }
    assert_eq!(
        seen.into_iter().collect::<Vec<_>>(),
        [CellPos::new(6, 2)],
        "isolated and edge cells never qualify"
    );
}

#[test]
fn a_grid_without_an_open_cell_falls_back_to_a_walkable_cell() {
    let grid = Grid::from_text("#.#\n.#.\n#.#").unwrap();
    for seed in 0..100 {
        let cell = random_open_cell(&grid, &mut Rng::seeded(seed)).unwrap();
        assert!(grid.is_walkable(cell), "seed {seed}: {cell:?}");
    }
    assert_eq!(
        random_open_cell(&Grid::from_text("##\n##").unwrap(), &mut Rng::seeded(1)),
        None
    );
}

/// A grid of `width` × `height` cells, all blocked but `open`.
fn walled(width: usize, height: usize, open: &[(u16, u16)]) -> Grid {
    let mut rows = vec![vec![b'#'; width]; height];
    for &(x, y) in open {
        rows[usize::from(y)][usize::from(x)] = b'.';
    }
    let text: Vec<String> = rows.into_iter().map(|row| String::from_utf8(row).unwrap()).collect();
    Grid::from_text(&text.join("\n")).unwrap()
}

#[test]
fn a_walkable_cell_is_its_own_nearest() {
    let grid = Grid::from_text("...\n...").unwrap();
    assert_eq!(
        nearest_walkable_cell(&grid, CellPos::new(1, 1), 0),
        Some(CellPos::new(1, 1))
    );
    assert_eq!(
        nearest_walkable_cell(&grid, CellPos::new(1, 1), 32),
        Some(CellPos::new(1, 1))
    );
}

#[test]
fn the_nearest_ring_wins_over_a_straighter_cell_farther_out() {
    // From (3, 3): (5, 5) is two steps away (diagonal), (3, 0) is three steps away in a straight line.
    let grid = walled(8, 8, &[(5, 5), (3, 0)]);
    assert_eq!(
        nearest_walkable_cell(&grid, CellPos::new(3, 3), 32),
        Some(CellPos::new(5, 5))
    );
}

#[test]
fn within_a_ring_the_straightest_cell_wins_then_the_lower_row_then_the_lower_column() {
    let from = CellPos::new(4, 4);
    // Ring 2: a corner (2, 2) and an edge middle (6, 4): the middle is closer in a straight line.
    let grid = walled(9, 9, &[(2, 2), (6, 4)]);
    assert_eq!(nearest_walkable_cell(&grid, from, 32), Some(CellPos::new(6, 4)));
    // Four cells at the same distance: the lower row wins, then the lower column.
    let grid = walled(9, 9, &[(6, 4), (4, 6), (2, 4), (4, 2)]);
    assert_eq!(nearest_walkable_cell(&grid, from, 32), Some(CellPos::new(4, 2)));
    let grid = walled(9, 9, &[(6, 4), (2, 4)]);
    assert_eq!(nearest_walkable_cell(&grid, from, 32), Some(CellPos::new(2, 4)));
}

#[test]
fn walls_do_not_stop_the_search() {
    // The player stands in a walled cell; the nearest walkable cell is behind a second wall.
    let grid = Grid::from_text("#####\n#####\n##.##\n#####\n....#").unwrap();
    assert_eq!(
        nearest_walkable_cell(&grid, CellPos::new(2, 0), 32),
        Some(CellPos::new(2, 2))
    );
}

#[test]
fn the_search_stops_at_its_bound() {
    // The only walkable cell is exactly 5 steps away.
    let grid = walled(12, 1, &[(10, 0)]);
    let from = CellPos::new(5, 0);
    assert_eq!(nearest_walkable_cell(&grid, from, 4), None);
    assert_eq!(nearest_walkable_cell(&grid, from, 5), Some(CellPos::new(10, 0)));
    assert_eq!(nearest_walkable_cell(&grid, from, 0), None);
}

#[test]
fn the_search_from_the_grid_edge_or_beyond_it_finds_cells_inside() {
    let grid = walled(4, 4, &[(3, 3)]);
    // From the corner (0, 0): no negative coordinates are read, (3, 3) is three steps away.
    assert_eq!(
        nearest_walkable_cell(&grid, CellPos::new(0, 0), 32),
        Some(CellPos::new(3, 3))
    );
    // From outside a grid that shrank: (6, 3) is three columns to the right of (3, 3).
    assert_eq!(
        nearest_walkable_cell(&grid, CellPos::new(6, 3), 32),
        Some(CellPos::new(3, 3))
    );
    assert_eq!(nearest_walkable_cell(&grid, CellPos::new(6, 3), 2), None);
    // From the largest coordinates: nothing overflows.
    assert_eq!(nearest_walkable_cell(&grid, CellPos::new(u16::MAX, u16::MAX), 32), None);
}

#[test]
fn a_landing_keeps_a_walkable_cell_and_draws_nothing() {
    let grid = Grid::from_text("....\n....").unwrap();
    let mut rng = Rng::seeded(7);
    let before = rng.clone();
    assert_eq!(
        landing_cell(&grid, CellPos::new(2, 1), &mut rng),
        Some(CellPos::new(2, 1))
    );
    assert_eq!(rng, before, "no draw when a cell is near enough");
}

#[test]
fn a_landing_beyond_the_radius_is_a_random_position_of_the_map() {
    // The only open room is far from (0, 0): more than LANDING_RADIUS steps away.
    let size = usize::from(LANDING_RADIUS) + 5;
    let far = u16::try_from(size - 2).unwrap();
    let room: Vec<(u16, u16)> = (far - 1..=far + 1)
        .flat_map(|x| (far - 1..=far + 1).map(move |y| (x, y)))
        .collect();
    let grid = walled(size + 1, size + 1, &room);
    let from = CellPos::new(0, 0);
    assert_eq!(nearest_walkable_cell(&grid, from, LANDING_RADIUS), None);
    for seed in 0..20 {
        assert_eq!(
            landing_cell(&grid, from, &mut Rng::seeded(seed)),
            Some(CellPos::new(far, far))
        );
    }
    assert_eq!(landing_cell(&walled(3, 3, &[]), from, &mut Rng::seeded(1)), None);
}

#[test]
fn the_search_reaches_the_farthest_cells_a_grid_can_have() {
    // Squared distances past `i32::MAX`: from the far corner of the coordinate space to a one-cell grid.
    let grid = Grid::from_text(".").unwrap();
    for at in [32_768, 40_000, u16::MAX] {
        assert_eq!(
            nearest_walkable_cell(&grid, CellPos::new(at, at), u16::MAX),
            Some(CellPos::new(0, 0)),
            "from ({at}, {at})"
        );
    }
    assert_eq!(
        nearest_walkable_cell(&grid, CellPos::new(u16::MAX, 0), u16::MAX - 1),
        None
    );
}

/// Council P3A: a grid counts its walkable and open cells row by row when it is made, so a random cell drawn by number
/// reads one row, and a grid with none answers at once, however large.
#[test]
fn a_grids_walkable_and_open_cells_are_counted_and_drawn_by_number() {
    let grid = Grid::from_text(
        ".#.#..#..\n\
         #.#.#...#\n\
         .#.#....#\n\
         #.#.#...#\n\
         .#.#.#.#.",
    )
    .unwrap();
    let walkable: Vec<CellPos> = (0..grid.height())
        .flat_map(|y| (0..grid.width()).map(move |x| CellPos::new(x, y)))
        .filter(|&cell| grid.is_walkable(cell))
        .collect();
    assert_eq!(grid.walkable_cells() as usize, walkable.len());
    for (n, &cell) in walkable.iter().enumerate() {
        assert_eq!(grid.nth_walkable(u32::try_from(n).unwrap()), Some(cell));
    }
    assert_eq!(grid.nth_walkable(grid.walkable_cells()), None);
    assert_eq!(grid.open_cells(), 1);
    assert_eq!(grid.nth_open(0), Some(CellPos::new(6, 2)));
    assert!(walkable.iter().all(|&cell| grid.is_open(cell) == open(&grid, cell)));

    // 2048 × 2048 cells, all blocked: no walkable cell, known at once.
    let blocked = Grid::from_cells(2048, 2048, vec![1; 2048 * 2048].into_boxed_slice()).unwrap();
    assert_eq!((blocked.walkable_cells(), blocked.open_cells()), (0, 0));
    let started = std::time::Instant::now();
    for seed in 0..1000 {
        let mut rng = Rng::seeded(seed);
        assert_eq!(landing_cell(&blocked, CellPos::new(1024, 1024), &mut rng), None);
        assert_eq!(random_open_cell(&blocked, &mut rng), None);
    }
    // One walkable cell in the last corner, far from where the search starts: found by number, not by a scan.
    let mut cells = vec![1; 2048 * 2048];
    cells[2048 * 2048 - 1] = 0;
    let sparse = Grid::from_cells(2048, 2048, cells.into_boxed_slice()).unwrap();
    for seed in 0..1000 {
        let mut rng = Rng::seeded(seed);
        assert_eq!(
            landing_cell(&sparse, CellPos::new(0, 0), &mut rng),
            Some(CellPos::new(2047, 2047))
        );
    }
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "3000 searches on 4 million cells took {:?}",
        started.elapsed()
    );
}
