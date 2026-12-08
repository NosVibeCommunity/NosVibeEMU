//! Paths on hand-built grids (`docs/spec/monsters/ai.md` §5, D86): walls, dead ends, diagonals and corners, the node
//! cap, the per-tick budget, the straight-step fallback and the route a walker keeps.

use content::{CellPos, Grid};
use world::GameTime;
use world::path::{
    MAX_NODES, PathFinder, ROUTE_STEPS, Reach, Route, SEARCHES_PER_TICK, Search, TICK_CELLS, neighbours, octile_cost,
    straight_step, walk,
};

/// A grid drawn as text: `#` blocked, anything else walkable.
fn grid(rows: &[&str]) -> Grid {
    Grid::from_text(&rows.join("\n")).expect("a drawn grid")
}

const fn at(x: u16, y: u16) -> CellPos {
    CellPos::new(x, y)
}

fn found(search: Search) -> Route {
    match search {
        Search::Found(route) => route,
        other => panic!("no path: {other:?}"),
    }
}

/// Every cell of a whole route from `from`, and checks each step is allowed.
fn cells(mut route: Route, grid: &Grid, from: CellPos) -> Vec<CellPos> {
    let mut out = vec![from];
    let mut cell = from;
    while let Some(next) = route.next(grid, cell) {
        assert!(cell.x.abs_diff(next.x) <= 1 && cell.y.abs_diff(next.y) <= 1);
        cell = next;
        out.push(cell);
    }
    out
}

#[test]
fn an_open_field_gives_a_shortest_path_with_diagonals() {
    let g = grid(&["........", "........", "........", "........", "........"]);
    let mut finder = PathFinder::new();
    let route = found(finder.find(&g, at(0, 0), at(6, 3), MAX_NODES));
    assert_eq!(route.goal(), at(6, 3));
    // Octile: three diagonals and three straight steps.
    assert_eq!(route.len(), 6);
    assert_eq!(*cells(route, &g, at(0, 0)).last().unwrap(), at(6, 3));
    assert_eq!(octile_cost(at(0, 0), at(6, 3)), 3 * 14 + 3 * 10);
}

#[test]
fn a_wall_is_walked_around() {
    let g = grid(&[
        "..........",
        "....#.....",
        "....#.....",
        "....#.....",
        "....#.....",
        "..........",
    ]);
    let mut finder = PathFinder::new();
    let route = found(finder.find(&g, at(2, 3), at(7, 3), MAX_NODES));
    let path = cells(route, &g, at(2, 3));
    assert_eq!(*path.last().unwrap(), at(7, 3));
    assert!(path.iter().all(|&c| g.is_walkable(c)), "{path:?}");
    // Around the top (row 0) or the bottom (row 5): both are as long; the search always takes the same one.
    let again = cells(found(finder.find(&g, at(2, 3), at(7, 3), MAX_NODES)), &g, at(2, 3));
    assert_eq!(path, again);
}

/// A diagonal step between two blocked cells, or past the corner of one, is not taken: the path goes around.
#[test]
fn corners_are_not_cut() {
    let g = grid(&["...", ".#.", "..."]);
    let mut finder = PathFinder::new();
    // From (0, 1) to (1, 0): the diagonal passes the corner of (1, 1); the path takes (0, 0) first.
    let path = cells(found(finder.find(&g, at(0, 1), at(1, 0), MAX_NODES)), &g, at(0, 1));
    assert_eq!(path, [at(0, 1), at(0, 0), at(1, 0)]);
    // Two walls touching at a corner: no squeezing between them.
    let g = grid(&[".#", "#."]);
    assert_eq!(finder.find(&g, at(0, 0), at(1, 1), MAX_NODES), Search::NotFound);
}

#[test]
fn a_dead_end_or_a_blocked_goal_finds_nothing() {
    let g = grid(&["..#...", "..#...", "..#...", "..#..."]);
    let mut finder = PathFinder::new();
    assert_eq!(finder.find(&g, at(0, 0), at(5, 0), MAX_NODES), Search::NotFound);
    assert_eq!(
        finder.find(&g, at(0, 0), at(2, 0), MAX_NODES),
        Search::NotFound,
        "the goal is a wall"
    );
    assert_eq!(
        finder.find(&g, at(0, 0), at(40, 0), MAX_NODES),
        Search::NotFound,
        "outside the grid"
    );
    let stats = finder.stats();
    assert_eq!((stats.searches, stats.not_found), (3, 3));
    // From the goal itself: an empty route ending there.
    let here = found(finder.find(&g, at(1, 1), at(1, 1), MAX_NODES));
    assert!(here.is_empty());
    assert_eq!(here.goal(), at(1, 1));
}

/// A search expands at most its cap: a goal that needs more is not found, the same goal with room is.
#[test]
fn the_node_cap_bounds_a_search() {
    let row = ".".repeat(100);
    let rows: Vec<&str> = (0..100).map(|_| row.as_str()).collect();
    let g = grid(&rows);
    let mut finder = PathFinder::new();
    // A wall-free straight line expands one cell per step: 50 steps need 50 expansions.
    assert_eq!(finder.find(&g, at(0, 0), at(50, 0), 10), Search::NotFound);
    assert!(finder.stats().expanded <= 10);
    let route = found(finder.find(&g, at(0, 0), at(50, 0), MAX_NODES));
    assert_eq!(route.goal(), at(50, 0));
    // An enclosed goal: the search gives up at the cap instead of reading the whole map.
    let mut rows: Vec<String> = (0..100).map(|_| ".".repeat(100)).collect();
    rows[48] = format!("{}###{}", ".".repeat(48), ".".repeat(49));
    rows[49] = format!("{}#.#{}", ".".repeat(48), ".".repeat(49));
    rows[50] = format!("{}###{}", ".".repeat(48), ".".repeat(49));
    let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
    let walled = grid(&refs);
    let before = finder.stats().expanded;
    assert_eq!(finder.find(&walled, at(0, 0), at(49, 49), MAX_NODES), Search::NotFound);
    assert_eq!(finder.stats().expanded - before, u64::from(MAX_NODES));
}

/// `ai.md` §5 (council P5A, Z21): a tick's searches expand at most [`TICK_CELLS`] cells together. A search runs only
/// while a whole search's cap still fits; the others wait for the next tick and are counted as the search cap's are.
/// Searches of a walled-in goal each expand the cap: four fit in a tick, the fifth waits.
#[test]
fn the_cells_a_tick_searches_are_bounded() {
    let mut rows: Vec<String> = (0..100).map(|_| ".".repeat(100)).collect();
    rows[48] = format!("{}###{}", ".".repeat(48), ".".repeat(49));
    rows[49] = format!("{}#.#{}", ".".repeat(48), ".".repeat(49));
    rows[50] = format!("{}###{}", ".".repeat(48), ".".repeat(49));
    let refs: Vec<&str> = rows.iter().map(String::as_str).collect();
    let walled = grid(&refs);
    let mut finder = PathFinder::new();
    let tick = GameTime::from_millis(100);
    let full = TICK_CELLS / MAX_NODES;
    assert_eq!(full, 4);
    for _ in 0..full {
        assert_eq!(finder.search(&walled, tick, at(0, 0), at(49, 49)), Search::NotFound);
    }
    assert_eq!(finder.stats().expanded, u64::from(TICK_CELLS));
    // Even a search of one step waits now: the budget holds no whole search's cap.
    assert_eq!(finder.search(&walled, tick, at(0, 0), at(1, 0)), Search::Deferred);
    assert_eq!(finder.stats().deferred, 1);
    let next = GameTime::from_millis(200);
    assert!(matches!(
        finder.search(&walled, next, at(0, 0), at(1, 0)),
        Search::Found(_)
    ));
    // Cheap searches are bounded by the search cap, not the cells: 64 short ones fit in a tick.
    let later = GameTime::from_millis(300);
    for _ in 0..SEARCHES_PER_TICK {
        assert!(matches!(
            finder.search(&walled, later, at(0, 0), at(3, 0)),
            Search::Found(_)
        ));
    }
}

/// At most [`SEARCHES_PER_TICK`] searches run at one time; the next ones are deferred and counted; a new tick
/// starts again.
#[test]
fn the_searches_of_a_tick_are_bounded() {
    let g = grid(&["....", "...."]);
    let mut finder = PathFinder::new();
    let tick = GameTime::from_millis(100);
    for _ in 0..SEARCHES_PER_TICK {
        assert!(matches!(finder.search(&g, tick, at(0, 0), at(3, 1)), Search::Found(_)));
    }
    assert_eq!(finder.search(&g, tick, at(0, 0), at(3, 1)), Search::Deferred);
    assert_eq!(finder.stats().deferred, 1);
    let next = GameTime::from_millis(200);
    assert!(matches!(finder.search(&g, next, at(0, 0), at(3, 1)), Search::Found(_)));
}

/// A route holds the first [`ROUTE_STEPS`] steps of a longer path and the path's end; `walk` takes a batch of them;
/// a step the grid no longer allows empties it.
#[test]
fn a_route_keeps_the_first_steps_and_the_end() {
    let row = ".".repeat(40);
    let g = grid(&[row.as_str()]);
    let mut finder = PathFinder::new();
    let mut route = found(finder.find(&g, at(0, 0), at(30, 0), MAX_NODES));
    assert_eq!((route.len(), route.goal()), (ROUTE_STEPS, at(30, 0)));
    assert_eq!(route.peek(at(0, 0), 3), Some(at(3, 0)));
    let cell = walk(&mut route, &g, at(0, 0), 4);
    assert_eq!(cell, at(4, 0));
    assert_eq!(route.len(), ROUTE_STEPS - 4);
    // The parts a recording keeps give the same route back.
    let (steps, len, goal) = route.parts();
    assert_eq!(Route::from_parts(steps, len, goal), Some(route));
    assert_eq!(Route::from_parts(steps, ROUTE_STEPS + 1, goal), None);
    // Bits beyond the steps are refused at every length, the full one too (21 steps fill 63 bits: bit 63 is never a
    // step's).
    assert_eq!(Route::from_parts(1 << 3, 1, goal), None);
    assert_eq!(Route::from_parts(1 << 63, ROUTE_STEPS, goal), None);
    assert!(Route::from_parts(u64::MAX >> 1, ROUTE_STEPS, goal).is_some());
    // A wall drawn on the way: the next step is refused and the route is empty.
    let mut blocked = row.clone().into_bytes();
    blocked[5] = b'#';
    let changed = grid(&[std::str::from_utf8(&blocked).unwrap()]);
    assert_eq!(route.next(&changed, cell), None);
    assert!(route.is_empty());
}

/// Without a path the walker takes one step toward its goal: the diagonal when allowed, else along the longer axis,
/// else the other.
/// The cells one allowed step from a cell, in row order: (2, 2) open but only through the blocked corner (2, 1) and
/// (1, 2) is left out, as is (2, 0) beside (2, 1) and (0, 2) beside (1, 2).
#[test]
fn neighbours_follow_the_corner_rule() {
    let g = grid(&["...", "..#", ".#."]);
    let cells: Vec<CellPos> = neighbours(&g, at(1, 1)).collect();
    assert_eq!(cells, [at(0, 0), at(1, 0), at(0, 1)]);
    let open = grid(&["...", "...", "..."]);
    assert_eq!(
        neighbours(&open, at(0, 0)).collect::<Vec<_>>(),
        [at(1, 0), at(0, 1), at(1, 1)]
    );
}

#[test]
fn the_straight_step_goes_toward_the_goal() {
    let g = grid(&["....", "....", "...."]);
    assert_eq!(straight_step(&g, at(0, 0), at(3, 2)), Some(at(1, 1)));
    assert_eq!(straight_step(&g, at(0, 0), at(3, 0)), Some(at(1, 0)));
    assert_eq!(straight_step(&g, at(1, 1), at(1, 1)), None);
    // The diagonal past a wall's corner is refused: the longer axis first.
    let g = grid(&["....", ".#..", "...."]);
    assert_eq!(straight_step(&g, at(0, 0), at(3, 2)), Some(at(1, 0)));
    let g = grid(&[".#", "#."]);
    assert_eq!(straight_step(&g, at(0, 0), at(1, 1)), None);
}

/// Scratch grows to the largest grid searched and is then reused: a second search on it allocates nothing more.
#[test]
fn scratch_is_kept_between_searches() {
    let row = ".".repeat(64);
    let rows: Vec<&str> = (0..64).map(|_| row.as_str()).collect();
    let g = grid(&rows);
    let mut finder = PathFinder::new();
    found(finder.find(&g, at(0, 0), at(63, 63), MAX_NODES));
    let bytes = finder.heap_bytes();
    assert!(bytes >= 64 * 64);
    found(finder.find(&g, at(63, 0), at(0, 63), MAX_NODES));
    assert_eq!(finder.heap_bytes(), bytes);
}

// The walk check's wall test (`docs/spec/world/movement.md` §2.8).

/// A wall on column 4 from row 0 to row 7, open below it on rows 8 and 9.
fn walled() -> Grid {
    let mut rows = vec!["....#....."; 8];
    rows.extend(["..........", ".........."]);
    grid(&rows)
}

#[test]
fn a_walk_across_a_wall_is_reachable_only_within_its_way_round() {
    let g = walled();
    let mut finder = PathFinder::new();
    // (3, 1) to (5, 1) is two cells straight; the way round the wall's foot is 6 down, 2 diagonals, 6 up: 148.
    assert_eq!(finder.walkable_within(&g, at(3, 1), at(5, 1), 147), Reach::Unreachable);
    assert_eq!(finder.walkable_within(&g, at(3, 1), at(5, 1), 148), Reach::Reached);
    // Near the foot the way round is short: (3, 6) down a cell, past the corner and up: 10 + 14 + 14 + 10 = 48.
    assert_eq!(finder.walkable_within(&g, at(3, 6), at(5, 6), 159), Reach::Reached);
    assert_eq!(finder.walkable_within(&g, at(3, 6), at(5, 6), 47), Reach::Unreachable);
}

#[test]
fn a_walk_may_cut_a_corner_but_not_slip_between_two_blocked_cells() {
    // A corner: (1, 1) is blocked, so (0, 1) → (1, 2)... and (0, 0) → (1, 1) is no step. (1, 0) → (2, 1) cuts the
    // corner of (1, 1): one cell beside it, (2, 0), is open.
    let corner = grid(&["...", ".#.", "..."]);
    let mut finder = PathFinder::new();
    assert_eq!(finder.walkable_within(&corner, at(1, 0), at(2, 1), 14), Reach::Reached);
    // Two blocked cells touching at a corner: (0, 1) and (1, 0) are blocked, (0, 0) and (1, 1) open: the diagonal
    // between them is no step, and there is no other way.
    let seam = grid(&["#.#", ".#.", "#.#"]);
    let mut finder = PathFinder::new();
    assert_eq!(
        finder.walkable_within(&seam, at(1, 0), at(0, 1), 1000),
        Reach::Unreachable
    );
    let seam = grid(&[".#", "#."]);
    assert_eq!(
        finder.walkable_within(&seam, at(0, 0), at(1, 1), 1000),
        Reach::Unreachable
    );
}

#[test]
fn a_walk_to_a_blocked_cell_or_from_off_the_grid_is_unreachable_and_onto_its_own_cell_reached() {
    let g = walled();
    let mut finder = PathFinder::new();
    assert_eq!(finder.walkable_within(&g, at(3, 1), at(4, 1), 1000), Reach::Unreachable);
    assert_eq!(
        finder.walkable_within(&g, at(30, 1), at(3, 1), 1000),
        Reach::Unreachable
    );
    assert_eq!(finder.walkable_within(&g, at(3, 1), at(3, 1), 0), Reach::Reached);
    // A start on the wall itself (an expected cell rounded onto it) still searches from there.
    assert_eq!(finder.walkable_within(&g, at(4, 7), at(3, 7), 10), Reach::Reached);
}

#[test]
fn a_walk_search_on_an_open_field_expands_only_its_line_and_allocates_once() {
    let g = grid(&[".........................."; 26]);
    let mut finder = PathFinder::new();
    assert_eq!(finder.walkable_within(&g, at(0, 0), at(20, 10), 400), Reach::Reached);
    let bytes = finder.heap_bytes();
    for _ in 0..100 {
        assert_eq!(finder.walkable_within(&g, at(0, 0), at(20, 10), 400), Reach::Reached);
    }
    assert_eq!(finder.heap_bytes(), bytes, "the scratch is kept");
    // The AI's statistics do not count the walk check.
    assert_eq!(finder.stats().searches, 0);
}
