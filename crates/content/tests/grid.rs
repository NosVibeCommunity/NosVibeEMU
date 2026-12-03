//! Grids: the client's bytes (`docs/spec/world/maps.md` §1) and the drawings of the synthetic content.

use content::{CellFlags, CellPos, Grid, GridError, TextGridError};

/// A grid file of `width` by `height` (signed little-endian) followed by `cells`.
fn file(width: i16, height: i16, cells: &[u8]) -> Vec<u8> {
    let mut bytes = width.to_le_bytes().to_vec();
    bytes.extend_from_slice(&height.to_le_bytes());
    bytes.extend_from_slice(cells);
    bytes
}

/// Source: reference server, map grid (width and height as signed 16-bit little-endian, then a byte per cell, row
/// after row); the client's `NStcData.NOS` entries have this form.
#[test]
fn a_grid_file_is_its_size_then_its_cells_row_after_row() {
    // 3 columns, 2 rows: row 0 = 00 01 02, row 1 = 10 11 3F.
    let bytes = file(3, 2, &[0x00, 0x01, 0x02, 0x10, 0x11, 0x3F]);
    let grid = Grid::parse(&bytes).unwrap();
    assert_eq!((grid.width(), grid.height()), (3, 2));
    assert_eq!(grid.cell(CellPos::new(1, 0)), Some(CellFlags::new(0x01)));
    assert_eq!(grid.cell(CellPos::new(0, 1)), Some(CellFlags::new(0x10)));
    assert_eq!(grid.cell(CellPos::new(2, 1)), Some(CellFlags::new(0x3F)));
    assert_eq!(grid.to_bytes(), bytes);
}

/// Outside the grid is not walkable (reference server: path finding helper, walkability check).
#[test]
fn walkability_is_bit_0_and_ends_at_the_edges() {
    let grid = Grid::parse(&file(2, 2, &[0x00, 0x01, 0xFE, 0x00])).unwrap();
    assert!(grid.is_walkable(CellPos::new(0, 0)));
    assert!(!grid.is_walkable(CellPos::new(1, 0)));
    // Every flag but bit 0: still walkable.
    assert!(grid.is_walkable(CellPos::new(0, 1)));
    assert!(grid.is_walkable(CellPos::new(1, 1)));
    assert_eq!(grid.cell(CellPos::new(2, 0)), None);
    assert_eq!(grid.cell(CellPos::new(0, 2)), None);
    assert!(!grid.is_walkable(CellPos::new(2, 1)));
    assert!(!grid.is_walkable(CellPos::new(u16::MAX, u16::MAX)));
}

/// Source: reference server, map cell flags: bit 0 not walkable, 1 blocks attacks, 2 unknown, 3 no monster aggro,
/// 4 no PvP, 5 mate doll.
#[test]
fn each_flag_is_its_own_bit() {
    let none = CellFlags::new(0);
    assert!(none.is_walkable() && none.lets_attacks_through() && none.allows_monster_aggro() && none.allows_pvp());
    assert!(!none.is_mate_doll_zone());
    let all = CellFlags::new(0b0011_1111);
    assert!(!all.is_walkable() && !all.lets_attacks_through() && !all.allows_monster_aggro() && !all.allows_pvp());
    assert!(all.is_mate_doll_zone());
    for (bit, check) in [
        (0x01, CellFlags::is_walkable as fn(CellFlags) -> bool),
        (0x02, CellFlags::lets_attacks_through),
        (0x08, CellFlags::allows_monster_aggro),
        (0x10, CellFlags::allows_pvp),
    ] {
        assert!(!check(CellFlags::new(bit)), "bit {bit:#x}");
        assert!(check(CellFlags::new(!bit & 0x3F)), "every bit but {bit:#x}");
    }
    assert!(CellFlags::new(0x20).is_mate_doll_zone());
    assert_eq!(CellFlags::new(0xC4).bits(), 0xC4);
}

/// Source: reference server, map grid reading (a file shorter than its header, a side not above zero, or cells that
/// are not width times height are refused).
#[test]
fn a_file_that_does_not_match_its_header_is_refused() {
    for len in 0..4 {
        assert_eq!(Grid::parse(&[0; 3][..len]), Err(GridError::TooShort { len }));
    }
    assert_eq!(
        Grid::parse(&file(0, 2, &[])),
        Err(GridError::NotPositive { width: 0, height: 2 })
    );
    assert_eq!(
        Grid::parse(&file(2, -1, &[])),
        Err(GridError::NotPositive { width: 2, height: -1 })
    );
    assert_eq!(
        Grid::parse(&file(2, 2, &[0; 3])),
        Err(GridError::WrongLength {
            width: 2,
            height: 2,
            cells: 3
        })
    );
    assert_eq!(
        Grid::parse(&file(2, 2, &[0; 5])),
        Err(GridError::WrongLength {
            width: 2,
            height: 2,
            cells: 5
        })
    );
    // A header alone: a grid of at least one cell needs it.
    assert_eq!(
        Grid::parse(&file(1, 1, &[])),
        Err(GridError::WrongLength {
            width: 1,
            height: 1,
            cells: 0
        })
    );
}

/// The largest side a file can hold is `i16::MAX`; a grid made in code cannot pass it either, so its file stays
/// readable.
#[test]
fn sides_end_at_i16_max() {
    let wide = Grid::from_cells(32_767, 1, vec![0; 32_767].into()).unwrap();
    assert_eq!(Grid::parse(&wide.to_bytes()).unwrap(), wide);
    assert_eq!(
        Grid::from_cells(32_768, 1, vec![0; 32_768].into()),
        Err(GridError::NotPositive {
            width: i16::MIN,
            height: 1
        })
    );
    assert_eq!(
        Grid::from_cells(1, 0, Box::default()),
        Err(GridError::NotPositive { width: 1, height: 0 })
    );
}

#[test]
fn a_drawing_is_dots_and_hashes_one_line_per_row() {
    let grid = Grid::from_text("#..\n.#.\n").unwrap();
    assert_eq!((grid.width(), grid.height()), (3, 2));
    assert_eq!(grid.cells(), &[1, 0, 0, 0, 1, 0]);
    // No last line end, and Windows line ends, give the same grid.
    assert_eq!(Grid::from_text("#..\r\n.#.").unwrap(), grid);
}

#[test]
fn a_drawing_that_is_not_a_rectangle_of_cells_is_refused_with_its_place() {
    assert_eq!(Grid::from_text(""), Err(TextGridError::Empty));
    assert_eq!(Grid::from_text("\n\n"), Err(TextGridError::Empty));
    assert_eq!(
        Grid::from_text("...\n..\n"),
        Err(TextGridError::Ragged {
            line: 2,
            expected: 3,
            found: 2
        })
    );
    assert_eq!(
        Grid::from_text("...\n..x\n"),
        Err(TextGridError::UnknownCell {
            line: 2,
            column: 3,
            found: 'x'
        })
    );
    // A trailing space is a cell too.
    assert_eq!(
        Grid::from_text("... \n"),
        Err(TextGridError::UnknownCell {
            line: 1,
            column: 4,
            found: ' '
        })
    );
    assert_eq!(Grid::from_text(&".".repeat(32_768)), Err(TextGridError::TooLarge));
}
