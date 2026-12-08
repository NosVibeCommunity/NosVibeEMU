//! The walk check's arithmetic against the reference server's walk handler (`docs/spec/world/movement.md` §2): its
//! floating-point formulas, evaluated by hand here, at the boundaries.

use content::{CellPos, WalkRules};
use rules::position::{
    WALK_BURST_MS, WALK_RATE_SLACK_PERCENT, WalkBudget, WalkTolerance, distance_squared, expected_cell,
    walk_duration_ms, walk_path_limit, within_reach,
};

/// The world settings' walk rules, the game data's values (`synthetic-content/world.toml`, `data/world.toml`).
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

// The walk budget (`docs/spec/world/movement.md` §2.7).

fn budget(speed: u8) -> WalkBudget {
    WalkBudget::new(WalkTolerance::new(RULES, speed, false), speed, RULES.cell_ms_at_speed_1)
}

/// A walk of `cells` straight cells at `speed`, in ms (the reference server's length).
fn cells_ms(cells: u16, speed: u8) -> u64 {
    walk_duration_ms(ORIGIN, offset(cells, 0), speed, RULES.cell_ms_at_speed_1)
}

/// Feeds the budget walks of `cells` cells arriving at `times` (ms, in order); how many were accepted before the first
/// refusal, and the time it came at.
fn chain(speed: u8, cells: u16, times: impl IntoIterator<Item = u64>) -> (usize, Option<u64>) {
    let budget = budget(speed);
    let mut owed = 0;
    let mut accepted = 0;
    for now in times {
        match budget.charge(now, owed, cells_ms(cells, speed)) {
            Some(end) => {
                owed = end;
                accepted += 1;
            }
            None => return (accepted, Some(now)),
        }
    }
    (accepted, None)
}

/// The longest straight walk the tolerance allows at `speed`, in whole cells.
fn longest(speed: u8) -> u16 {
    (WalkTolerance::new(RULES, speed, false).tenths() / 10) as u16
}

#[test]
fn the_allowance_is_two_tolerance_lengths_and_the_burst() {
    // Speed 14: 10.6 cells × 2500 / 14 = 1892 ms each.
    assert_eq!(budget(14).allowance_ms(), 2 * 1892 + WALK_BURST_MS);
    // A walk is charged its length shortened by the rate slack: 1785 ms × 100 / 120.
    assert_eq!(WALK_RATE_SLACK_PERCENT, 20);
    assert_eq!(WalkBudget::charge_ms(1785), 1487);
    // A walk is charged from the end of what is owed, or from now when that is past.
    assert_eq!(budget(14).charge(1000, 0, 1200), Some(2000));
    assert_eq!(budget(14).charge(1000, 1500, 1200), Some(2500));
    // Exactly the allowance ahead is accepted, a millisecond more is not.
    let allowance = budget(14).allowance_ms();
    assert_eq!(budget(14).charge(0, allowance - 1000, 1200), Some(allowance));
    assert_eq!(budget(14).charge(0, allowance - 999, 1200), None);
}

#[test]
fn honest_chains_pass_at_every_speed_and_cadence() {
    // A client walks a long way in walks of `cells` cells, each lasting what the reference server says, and sends
    // the next one when it has walked `sent_at` percent of the current one (0: as it starts it, 100: as it arrives):
    // walk k arrives at (k - 1 + sent_at) × length, the first at 0. Two hundred walks, none refused.
    for speed in 10..=59 {
        for cells in [1, 2, 5, longest(speed)] {
            let length = cells_ms(cells, speed);
            for sent_at in [0, 50, 100] {
                let times = (0..200u64).map(|k| {
                    if k == 0 {
                        0
                    } else {
                        (k - 1) * length + length * sent_at / 100
                    }
                });
                assert_eq!(
                    chain(speed, cells, times),
                    (200, None),
                    "speed {speed}, {cells} cells, sent {sent_at} % in"
                );
            }
        }
    }
}

#[test]
fn honest_chains_pass_a_network_stall() {
    // The client sends each walk as it starts the one before (the most ahead it is), and the network holds every
    // walk of one second (from 10 s to 11 s) back to its end: they all arrive at once.
    for speed in 10..=59 {
        for cells in [1, 3, longest(speed)] {
            let length = cells_ms(cells, speed);
            let times = (0..100u64).map(|k| {
                let sent = k.saturating_sub(1) * length;
                if (10_000..11_000).contains(&sent) { 11_000 } else { sent }
            });
            assert_eq!(chain(speed, cells, times), (100, None), "speed {speed}, {cells} cells");
        }
    }
}

#[test]
fn short_walks_in_a_row_gain_nothing() {
    // The exploit: one-cell walks every 10 ms, each within the tolerance of the last. At speed 14 one cell lasts
    // 178 ms (148 charged): the budget runs out after about allowance / 138 ms of them.
    let (accepted, refused_at) = chain(14, 1, (0..1000).map(|k| k * 10));
    assert!(refused_at.is_some());
    let covered = accepted as u64;
    // What the speed allows at its fastest rate in the time they took, plus the allowance once.
    let allowed = (refused_at.unwrap() + budget(14).allowance_ms()) / WalkBudget::charge_ms(178);
    assert!(covered <= allowed + 1, "{covered} cells, {allowed} allowed");
    assert!(covered < 40, "{covered} cells in {} ms", refused_at.unwrap());
}

#[test]
fn walking_faster_than_the_rate_slack_runs_out_and_slower_never_does() {
    // Ten-cell walks at speed 14 (1785 ms each), sent every 1400 ms: 27 % fast, refused after a while; every 1500 ms
    // (19 % fast) forever.
    let (_, refused) = chain(14, 10, (0..500).map(|k| k * 1400));
    assert!(refused.is_some_and(|at| at < 60_000), "{refused:?}");
    assert_eq!(chain(14, 10, (0..500).map(|k| k * 1500)), (500, None));
}

#[test]
fn the_way_round_a_wall_may_be_half_again_the_tolerance() {
    assert_eq!(walk_path_limit(WalkTolerance::new(RULES, 14, false)), 159);
    assert_eq!(walk_path_limit(WalkTolerance::new(RULES, 13, false)), 153);
}
