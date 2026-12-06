//! The walk check's arithmetic against the reference server's walk handler (`docs/spec/world/movement.md` §2): its
//! floating-point formulas, evaluated by hand here, at the boundaries.

use content::{CellPos, WalkRules};
use rules::position::{WalkTolerance, distance_squared, expected_cell, walk_duration_ms, within_reach};

/// The world settings' walk rules, the reference server's values (`synthetic-content/world.toml`).
const RULES: WalkRules = WalkRules {
    base_distance: 5,
    distance_per_10_speed: 4,
    vehicle_margin: 3,
    cell_ms_at_speed_1: 2500,
};

const ORIGIN: CellPos = CellPos::new(20, 20);

fn offset(dx: u16, dy: u16) -> CellPos {
    CellPos::new(ORIGIN.x + dx, ORIGIN.y + dy)
}

fn allows(speed: u8, dx: u16, dy: u16) -> bool {
    WalkTolerance::new(RULES, speed, false).allows(ORIGIN, offset(dx, dy))
}

#[test]
fn the_tolerance_is_five_cells_plus_four_tenths_per_point_of_speed() {
    // Reference: `speed × 0.4 + 3 + 2`, plus 3 on a vehicle.
    assert_eq!(WalkTolerance::new(RULES, 13, false).tenths(), 102);
    assert_eq!(WalkTolerance::new(RULES, 14, false).tenths(), 106);
    assert_eq!(WalkTolerance::new(RULES, 15, false).tenths(), 110);
    assert_eq!(WalkTolerance::new(RULES, 14, true).tenths(), 136);
    // A speed of 0 counts as 1.
    assert_eq!(WalkTolerance::new(RULES, 0, false).tenths(), 54);
}

#[test]
fn a_mage_at_speed_13_may_land_10_2_cells_away() {
    assert!(allows(13, 10, 0));
    assert!(!allows(13, 11, 0));
    // √104 ≈ 10.198 is inside 10.2, √109 ≈ 10.440 is not: the comparison of squares keeps the tenths.
    assert!(allows(13, 10, 2));
    assert!(!allows(13, 10, 3));
}

#[test]
fn a_swordsman_at_speed_14_may_land_10_6_cells_away() {
    assert!(allows(14, 10, 0));
    assert!(!allows(14, 11, 0));
    // √109 ≈ 10.440 inside, √113 ≈ 10.630 outside.
    assert!(allows(14, 10, 3));
    assert!(!allows(14, 7, 8));
}

#[test]
fn an_archer_at_speed_15_may_land_exactly_on_the_limit() {
    // 15 × 0.4 + 5 = 11: the reference refuses only a distance above it.
    assert!(allows(15, 11, 0));
    assert!(!allows(15, 12, 0));
    // √117 ≈ 10.817 inside, √125 ≈ 11.180 outside.
    assert!(allows(15, 9, 6));
    assert!(!allows(15, 10, 5));
}

#[test]
fn a_vehicle_adds_three_cells() {
    let on_foot = WalkTolerance::new(RULES, 14, false);
    let riding = WalkTolerance::new(RULES, 14, true);
    assert!(!on_foot.allows(ORIGIN, offset(13, 0)));
    assert!(riding.allows(ORIGIN, offset(13, 0)));
    assert!(!riding.allows(ORIGIN, offset(14, 0)));
}

#[test]
fn a_standing_player_may_always_step_on_its_own_cell() {
    assert!(WalkTolerance::new(RULES, 0, false).allows(ORIGIN, ORIGIN));
}

#[test]
fn the_tolerance_holds_at_the_far_corners_of_the_largest_grid() {
    let corner = CellPos::new(u16::MAX, u16::MAX);
    let widest = WalkRules {
        base_distance: u16::MAX,
        distance_per_10_speed: u16::MAX,
        vehicle_margin: u16::MAX,
        cell_ms_at_speed_1: u32::MAX,
    };
    assert!(!WalkTolerance::new(RULES, 255, true).allows(CellPos::new(0, 0), corner));
    assert!(WalkTolerance::new(widest, 255, true).allows(CellPos::new(0, 0), corner));
    assert_eq!(distance_squared(CellPos::new(0, 0), corner), 2 * 65_535 * 65_535);
}

#[test]
fn a_walk_lasts_its_length_times_2500_ms_over_the_speed_rounded_down() {
    // 10 cells at 14: 10 / 14 × 2.5 s = 1785.71 ms.
    assert_eq!(walk_duration_ms(ORIGIN, offset(10, 0), 14, 2500), 1785);
    // √2 cells at 10: 353.55 ms.
    assert_eq!(walk_duration_ms(ORIGIN, offset(1, 1), 10, 2500), 353);
    // 5 cells (3, 4) at 25: exactly 500 ms.
    assert_eq!(walk_duration_ms(ORIGIN, offset(3, 4), 25, 2500), 500);
    assert_eq!(walk_duration_ms(ORIGIN, ORIGIN, 14, 2500), 0);
    // Speed 0 counts as 1; the largest inputs do not overflow.
    assert_eq!(walk_duration_ms(ORIGIN, offset(1, 0), 0, 2500), 2500);
    let far = walk_duration_ms(CellPos::new(0, 0), CellPos::new(u16::MAX, u16::MAX), 1, u32::MAX);
    // ⌊√2 × 65535 × (2³² − 1)⌋, computed with an exact integer square root.
    assert_eq!(far, 398_059_655_439_180);
}

#[test]
fn the_expected_cell_moves_along_the_walk_with_the_time() {
    let to = offset(10, 4);
    assert_eq!(expected_cell(ORIGIN, to, 0, 1000), ORIGIN);
    assert_eq!(expected_cell(ORIGIN, to, 250, 1000), offset(2, 1));
    assert_eq!(expected_cell(ORIGIN, to, 999, 1000), to);
    assert_eq!(expected_cell(ORIGIN, to, 1000, 1000), to);
    assert_eq!(
        expected_cell(ORIGIN, to, 5000, 1000),
        to,
        "after the walk, on its target"
    );
    assert_eq!(expected_cell(ORIGIN, to, 0, 0), to, "a walk that takes no time");
    // Backwards too.
    assert_eq!(expected_cell(to, ORIGIN, 250, 1000), offset(8, 3));
}

#[test]
fn the_expected_cell_rounds_a_half_to_the_even_cell() {
    // Reference: a conversion of the double to a 16-bit number, which rounds a half to even.
    let walk = |from: u16, to: u16, elapsed| expected_cell(CellPos::new(from, 0), CellPos::new(to, 0), elapsed, 2).x;
    assert_eq!(walk(0, 1, 1), 0, "0.5 → 0");
    assert_eq!(walk(0, 3, 1), 2, "1.5 → 2");
    assert_eq!(walk(0, 5, 1), 2, "2.5 → 2");
    assert_eq!(walk(1, 2, 1), 2, "1.5 → 2, not 1 + round(0.5)");
    assert_eq!(walk(5, 0, 1), 2, "2.5 → 2 backwards");
    // Not a half: the nearest cell.
    assert_eq!(expected_cell(CellPos::new(0, 0), CellPos::new(10, 0), 1, 3).x, 3);
    assert_eq!(expected_cell(CellPos::new(0, 0), CellPos::new(10, 0), 2, 3).x, 7);
    assert_eq!(
        expected_cell(CellPos::new(u16::MAX, 0), CellPos::new(u16::MAX - 1, 0), 1, 2).x,
        u16::MAX - 1,
        "65534.5 → 65534"
    );
}

#[test]
fn a_cell_is_within_reach_on_each_axis() {
    // Reference: portal request handler (within one cell on both axes: the eight neighbours and the cell itself).
    let portal = CellPos::new(10, 10);
    for (x, y) in [(9, 9), (10, 9), (11, 11), (11, 9), (10, 10)] {
        assert!(within_reach(portal, CellPos::new(x, y), 1), "({x}, {y})");
    }
    for (x, y) in [(8, 10), (12, 10), (10, 12), (12, 12)] {
        assert!(!within_reach(portal, CellPos::new(x, y), 1), "({x}, {y})");
    }
    assert!(within_reach(portal, portal, 0));
    assert!(!within_reach(
        CellPos::new(0, 0),
        CellPos::new(u16::MAX, 0),
        u16::MAX - 1
    ));
}

/// A pull ends `cells` from the caster on the line to the target (the coordinates truncated), only when the whole
/// line from the target is walkable and the target stands further than that.
///
/// Source: reference server, the "draws enemies" effect (40.2).
#[test]
fn a_pull_ends_next_to_the_caster_along_a_clear_line() {
    use rules::position::pulled_to;
    let open = |_: CellPos| true;
    let at = |x, y| CellPos::new(x, y);
    assert_eq!(pulled_to(at(10, 10), at(10, 18), 1, open), Some(at(10, 11)));
    // Octile distance 7: x 12 / 7 = 1, y 6 / 7 = 0, truncated.
    assert_eq!(pulled_to(at(0, 0), at(6, 3), 2, open), Some(at(1, 0)));
    assert_eq!(
        pulled_to(at(10, 10), at(10, 11), 1, open),
        None,
        "within the cells: it stays"
    );
    let wall = |cell: CellPos| cell != at(10, 14);
    assert_eq!(
        pulled_to(at(10, 10), at(10, 18), 1, wall),
        None,
        "a blocked line cancels it"
    );
    let under = |cell: CellPos| cell != at(10, 18);
    assert_eq!(
        pulled_to(at(10, 10), at(10, 18), 1, under),
        None,
        "its own cell blocked too"
    );
}

/// A push ends `cells` further from the caster on the line through both, on the last walkable cell before a blocked
/// one or the grid's edge; nothing when the two share a cell.
///
/// Source: reference server, the push away from the sender (40.1).
#[test]
fn a_push_stops_before_a_wall_or_the_edge() {
    use rules::position::pushed_to;
    let open = |_: CellPos| true;
    let at = |x, y| CellPos::new(x, y);
    assert_eq!(pushed_to(at(10, 10), at(10, 12), 3, open), Some(at(10, 15)));
    let wall = |cell: CellPos| cell != at(10, 14);
    assert_eq!(pushed_to(at(10, 10), at(10, 12), 3, wall), Some(at(10, 13)));
    assert_eq!(pushed_to(at(0, 5), at(0, 2), 4, open), Some(at(0, 0)), "the edge");
    assert_eq!(pushed_to(at(4, 4), at(4, 4), 3, open), None);
    let stuck = |cell: CellPos| cell != at(10, 13);
    assert_eq!(pushed_to(at(10, 10), at(10, 12), 3, stuck), None, "it cannot move");
}
