//! Random cells of a grid: a random position needs room around it, as the reference server's does.

use content::{CellPos, Grid};
use world::{Rng, random_open_cell};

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
