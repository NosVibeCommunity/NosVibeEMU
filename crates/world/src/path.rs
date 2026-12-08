//! Paths on a map's grid: A* over the eight neighbours of a cell, with scratch space the shard owns
//! (`docs/spec/monsters/ai.md` §5, D86).
//!
//! - [`PathFinder`]: one per shard (the [`crate::World`] holds it). Its per-cell scratch is sized for the largest grid
//!   it has searched and kept, so a search allocates nothing once warm (plan §6). A search expands at most
//!   [`MAX_NODES`] cells; the shard runs at most [`SEARCHES_PER_TICK`] per tick, expanding at most [`TICK_CELLS`]
//!   together ([`PathFinder::search`]).
//! - [`Route`]: the first [`ROUTE_STEPS`] steps of a path, packed in 8 bytes, with the cell the path ends on. A monster
//!   keeps one, so a chaser searches again only when its target walks away from the route's end.
//! - [`straight_step`]: one step toward a cell without a search, the fallback when a search finds nothing.
//!
//! Rules: a step goes to any of the eight neighbours; a cell outside the grid or not walkable is never entered; a
//! diagonal step needs both cells beside it walkable (no corner cutting). Costs are 10 straight and 14 diagonal, the
//! estimate the octile distance, so the path is a shortest one; ties go to the cell nearer the goal, then to the cell
//! of the lower index (row, then column): the same search gives the same path on every run.

use crate::time::GameTime;
use content::{CellFlags, CellPos, Grid};

/// The most cells one search expands before it gives up (D86).
pub const MAX_NODES: u32 = 4096;

/// The most searches the shard runs in one tick (D86); a caller refused waits for the next tick.
pub const SEARCHES_PER_TICK: u16 = 64;

/// The most cells the searches of one tick expand together (`docs/spec/monsters/ai.md` §5, question 2 settled): a
/// search runs only while a whole search's cap ([`MAX_NODES`]) still fits, so a tick never expands more; a search
/// refused waits for the next tick, counted as the search cap's refusals are. 16,384 cells take about 1.5 ms on the
/// largest grid, within plan §11's 2 ms per busy map tick, where 64 searches at the cap would take about 25 ms.
pub const TICK_CELLS: u32 = 16_384;

/// The steps a [`Route`] holds: 21 steps of 3 bits fill its 64 bits.
pub const ROUTE_STEPS: u8 = 21;

/// The cost of a straight step.
const STRAIGHT: u32 = 10;
/// The cost of a diagonal step (√2 × 10, rounded).
const DIAGONAL: u32 = 14;

/// The eight directions, as (column, row) steps: the four straight ones first, then the diagonals. A step's number
/// in a [`Route`] is its index here.
const DIRECTIONS: [(i8, i8); 8] = [(0, -1), (1, 0), (0, 1), (-1, 0), (1, -1), (1, 1), (-1, 1), (-1, -1)];

/// The marker of a closed cell in [`Node::parent`]; the low bits hold the direction it was reached by.
const CLOSED: u8 = 0x80;
/// The marker of a cell with no parent (the start).
const NO_PARENT: u8 = 0x0f;

/// The octile distance between two cells, in the costs' units (10 a straight step, 14 a diagonal).
#[must_use]
pub fn octile_cost(a: CellPos, b: CellPos) -> u32 {
    let (dx, dy) = (u32::from(a.x.abs_diff(b.x)), u32::from(a.y.abs_diff(b.y)));
    let (low, high) = if dx < dy { (dx, dy) } else { (dy, dx) };
    DIAGONAL * low + STRAIGHT * (high - low)
}

/// The cell one step from `cell` in direction `dir` (an index of [`DIRECTIONS`]), when it lies on a grid of that
/// size.
fn neighbour(cell: CellPos, dir: usize, width: u16, height: u16) -> Option<CellPos> {
    let (dx, dy) = DIRECTIONS[dir];
    let x = cell.x.checked_add_signed(i16::from(dx))?;
    let y = cell.y.checked_add_signed(i16::from(dy))?;
    (x < width && y < height).then_some(CellPos::new(x, y))
}

/// Whether a step from `from` in direction `dir` may be taken: the cell it leads to is walkable, and for a diagonal
/// both cells beside it are too. The cell it leads to.
fn step(grid: &Grid, from: CellPos, dir: usize) -> Option<CellPos> {
    let to = neighbour(from, dir, grid.width(), grid.height())?;
    if !grid.is_walkable(to) {
        return None;
    }
    if dir >= 4 {
        // A diagonal: the straight cells on both sides (its column at our row, our column at its row).
        if !grid.is_walkable(CellPos::new(to.x, from.y)) || !grid.is_walkable(CellPos::new(from.x, to.y)) {
            return None;
        }
    }
    Some(to)
}

/// The directions in row order (row, then column), the order [`neighbours`] gives its cells in.
const ROW_ORDER: [usize; 8] = [7, 0, 4, 3, 1, 6, 2, 5];

/// The cells one allowed step from `cell` takes to, under the path's rules (walkable, no corner cutting), in row
/// order: where a walker may stand next to `cell` and reach it in one step.
pub fn neighbours(grid: &Grid, cell: CellPos) -> impl Iterator<Item = CellPos> + '_ {
    ROW_ORDER.into_iter().filter_map(move |dir| step(grid, cell, dir))
}

/// The direction of a step from `from` to `to`, when they are neighbours.
fn direction_between(from: CellPos, to: CellPos) -> Option<usize> {
    let dx = i32::from(to.x) - i32::from(from.x);
    let dy = i32::from(to.y) - i32::from(from.y);
    DIRECTIONS
        .iter()
        .position(|&(x, y)| i32::from(x) == dx && i32::from(y) == dy)
}

/// One step from `from` toward `to` without a search, the fallback of a failed one (D86): the diagonal step toward it
/// when allowed, else the straight step along the longer axis, else along the other; `None` when none is allowed or
/// `from` is `to`.
#[must_use]
pub fn straight_step(grid: &Grid, from: CellPos, to: CellPos) -> Option<CellPos> {
    let sx = i32::from(to.x).cmp(&i32::from(from.x)) as i32;
    let sy = i32::from(to.y).cmp(&i32::from(from.y)) as i32;
    if (sx, sy) == (0, 0) {
        return None;
    }
    let toward = |dx: i32, dy: i32| {
        let near = CellPos::new(
            from.x.checked_add_signed(dx as i16)?,
            from.y.checked_add_signed(dy as i16)?,
        );
        step(grid, from, direction_between(from, near)?)
    };
    let longer_x = from.x.abs_diff(to.x) >= from.y.abs_diff(to.y);
    let straight = if longer_x {
        [(sx, 0), (0, sy)]
    } else {
        [(0, sy), (sx, 0)]
    };
    let diagonal = (sx != 0 && sy != 0).then(|| toward(sx, sy)).flatten();
    diagonal.or_else(|| {
        straight
            .iter()
            .filter(|&&(dx, dy)| (dx, dy) != (0, 0))
            .find_map(|&(dx, dy)| toward(dx, dy))
    })
}

/// The first steps of a path and the cell the whole path ends on: what a walking monster keeps (8 bytes of steps, 3
/// bits each, the first in the lowest bits).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Route {
    steps: u64,
    len: u8,
    goal: CellPos,
}

impl Route {
    /// No route.
    pub const NONE: Self = Self {
        steps: 0,
        len: 0,
        goal: CellPos::new(0, 0),
    };

    /// A route of `directions` (indexes of the eight directions, at most [`ROUTE_STEPS`] read) to `goal`.
    fn of(directions: impl Iterator<Item = u8>, goal: CellPos) -> Self {
        let mut route = Self { steps: 0, len: 0, goal };
        for dir in directions.take(usize::from(ROUTE_STEPS)) {
            route.steps |= u64::from(dir & 7) << (3 * route.len);
            route.len += 1;
        }
        route
    }

    /// Its parts as a recording keeps them: the packed steps, how many, the goal ([`Route::from_parts`]).
    #[must_use]
    pub const fn parts(&self) -> (u64, u8, CellPos) {
        (self.steps, self.len, self.goal)
    }

    /// The route of [`Route::parts`]; `None` when `len` is above [`ROUTE_STEPS`] or bits beyond the steps are set.
    #[must_use]
    pub const fn from_parts(steps: u64, len: u8, goal: CellPos) -> Option<Self> {
        // `3 × len` is at most 63, so the shift is defined at every length, the full one included (bit 63).
        if len > ROUTE_STEPS || steps >> (3 * len as u32) != 0 {
            return None;
        }
        Some(Self { steps, len, goal })
    }

    /// Whether it holds no step.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The steps left.
    #[must_use]
    pub const fn len(&self) -> u8 {
        self.len
    }

    /// The cell the whole path ends on (beyond the steps held when the path is longer).
    #[must_use]
    pub const fn goal(&self) -> CellPos {
        self.goal
    }

    /// Takes the next step from `from` on `grid`: the cell it leads to, or `None` when the route is empty or the step
    /// is no longer allowed (the grid changed); a refused step empties the route.
    pub fn next(&mut self, grid: &Grid, from: CellPos) -> Option<CellPos> {
        if self.len == 0 {
            return None;
        }
        let dir = (self.steps & 7) as usize;
        let Some(to) = step(grid, from, dir) else {
            *self = Self::NONE;
            return None;
        };
        self.steps >>= 3;
        self.len -= 1;
        Some(to)
    }

    /// The cell after `n` more steps from `from`, without taking them or checking the grid; `None` past the steps
    /// held.
    #[must_use]
    pub fn peek(&self, from: CellPos, n: u8) -> Option<CellPos> {
        if n > self.len {
            return None;
        }
        let mut cell = from;
        let mut steps = self.steps;
        for _ in 0..n {
            let (dx, dy) = DIRECTIONS[(steps & 7) as usize];
            cell = CellPos::new(
                cell.x.checked_add_signed(i16::from(dx))?,
                cell.y.checked_add_signed(i16::from(dy))?,
            );
            steps >>= 3;
        }
        Some(cell)
    }
}

impl Default for Route {
    fn default() -> Self {
        Self::NONE
    }
}

/// What [`PathFinder::walkable_within`] answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// A way exists within the cost.
    Reached,
    /// None does (or the target is not walkable, or `from` lies off the grid).
    Unreachable,
    /// [`MAX_NODES`] cells expanded without an answer: only a cost far above any player's tolerance gets here.
    GaveUp,
}

/// What [`PathFinder::search`] answered.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Search {
    /// A path: its first steps and its end. An empty route when the start is the goal.
    Found(Route),
    /// No path within [`MAX_NODES`] expanded cells (or none at all, or the goal is not walkable).
    NotFound,
    /// The tick's [`SEARCHES_PER_TICK`] or [`TICK_CELLS`] are spent: ask again at the next tick.
    Deferred,
}

/// What the searches did since the shard started: the AI's budget numbers (`docs/spec/monsters/ai.md` §5).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct PathStats {
    /// Searches run.
    pub searches: u64,
    /// Of those, the ones that found no path.
    pub not_found: u64,
    /// Searches refused because the tick's budget (searches or cells) was spent.
    pub deferred: u64,
    /// Cells expanded, over every search.
    pub expanded: u64,
}

/// The scratch of one cell: `stamp` says which search wrote it (a cell of another search counts as untouched).
#[derive(Clone, Copy, Debug, Default)]
struct Node {
    /// The cost from the start; at most `MAX_NODES × 14`, below `u16::MAX`.
    g: u16,
    stamp: u16,
    /// The direction it was reached by (low bits), [`CLOSED`] once expanded.
    parent: u8,
}

/// Bit shifts for packing `(f, h, cell_index)` into a `u64` min-heap key.
/// `cell_index < 2^24` (up to 16M cells), `h < 2^20`, `f = g + h < 2^20`.
const H_SHIFT: u32 = 24;
const F_SHIFT: u32 = 44;
const INDEX_MASK: u64 = (1 << H_SHIFT) - 1;

#[inline]
const fn pack_key(f: u32, h: u32, index: usize) -> u64 {
    ((f as u64) << F_SHIFT) | ((h as u64) << H_SHIFT) | (index as u64 & INDEX_MASK)
}

/// Compact 4-ary min-heap of packed `u64` open-list keys: half the tree depth of a binary heap and four contiguous
/// children per cache line.
#[derive(Debug, Default)]
struct MinHeap4 {
    data: Vec<u64>,
}

impl MinHeap4 {
    #[inline]
    fn clear(&mut self) {
        self.data.clear();
    }

    #[inline]
    fn capacity(&self) -> usize {
        self.data.capacity()
    }

    #[inline]
    fn push(&mut self, value: u64) {
        let mut i = self.data.len();
        self.data.push(value);
        while i > 0 {
            let parent = (i - 1) >> 2;
            let pval = self.data[parent];
            if value >= pval {
                break;
            }
            self.data[i] = pval;
            i = parent;
        }
        self.data[i] = value;
    }

    #[inline]
    fn pop(&mut self) -> Option<u64> {
        let len = self.data.len();
        if len == 0 {
            return None;
        }
        let min = self.data[0];
        let last = self.data.pop()?;
        let new_len = len - 1;
        if new_len == 0 {
            return Some(min);
        }
        let mut i = 0;
        loop {
            let first = (i << 2) + 1;
            if first >= new_len {
                break;
            }
            let mut best = first;
            let mut best_val = self.data[first];
            let end = (first + 4).min(new_len);
            let mut c = first + 1;
            while c < end {
                let v = self.data[c];
                if v < best_val {
                    best_val = v;
                    best = c;
                }
                c += 1;
            }
            if last <= best_val {
                break;
            }
            self.data[i] = best_val;
            i = best;
        }
        self.data[i] = last;
        Some(min)
    }
}

/// The A* search of a shard and its scratch (see the module documentation). Deterministic, and allocation-free once
/// its buffers have grown to the largest grid searched.
#[derive(Debug, Default)]
pub struct PathFinder {
    /// One per cell of the largest grid searched so far.
    nodes: Vec<Node>,
    /// The current search's stamp (0 is never one).
    stamp: u16,
    /// The open cells: packed `(f, h, cell index)`, smallest first.
    open: MinHeap4,
    /// The path's directions while it is read back from the goal.
    back: Vec<u8>,
    /// The tick the searches of `in_tick` were counted in.
    tick: Option<GameTime>,
    /// Searches run in that tick.
    in_tick: u16,
    /// Cells those searches expanded.
    cells_in_tick: u32,
    stats: PathStats,
}

impl PathFinder {
    /// A path finder with no scratch yet.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// What the searches did so far.
    #[must_use]
    pub const fn stats(&self) -> PathStats {
        self.stats
    }

    /// The bytes its scratch holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.nodes.capacity() * size_of::<Node>() + self.open.capacity() * size_of::<u64>() + self.back.capacity()
    }

    /// Whether a search may run at `now`: at most [`SEARCHES_PER_TICK`] per distinct time (one shard tick runs all its
    /// instances at one time), and only while [`TICK_CELLS`] holds a whole search's cap. Counts it when it may, and the
    /// refusal when not.
    fn admit(&mut self, now: GameTime) -> bool {
        if self.tick != Some(now) {
            self.tick = Some(now);
            self.in_tick = 0;
            self.cells_in_tick = 0;
        }
        if self.in_tick >= SEARCHES_PER_TICK || self.cells_in_tick.saturating_add(MAX_NODES) > TICK_CELLS {
            self.stats.deferred += 1;
            return false;
        }
        self.in_tick += 1;
        true
    }

    /// A path from `from` to `to` on `grid`, within the tick's budget at `now` (see [`Search`]).
    pub fn search(&mut self, grid: &Grid, now: GameTime, from: CellPos, to: CellPos) -> Search {
        if !self.admit(now) {
            return Search::Deferred;
        }
        let before = self.stats.expanded;
        let found = self.find(grid, from, to, MAX_NODES);
        let expanded = u32::try_from(self.stats.expanded - before).unwrap_or(u32::MAX);
        self.cells_in_tick = self.cells_in_tick.saturating_add(expanded);
        found
    }

    /// A path from `from` to `to` on `grid`, expanding at most `max_nodes` cells (clamped to [`MAX_NODES`]), outside
    /// the tick's budget: for tests and benches.
    pub fn find(&mut self, grid: &Grid, from: CellPos, to: CellPos, max_nodes: u32) -> Search {
        self.stats.searches += 1;
        let found = self.run(grid, from, to, max_nodes.min(MAX_NODES));
        if found.is_none() {
            self.stats.not_found += 1;
        }
        found.map_or(Search::NotFound, Search::Found)
    }

    fn run(&mut self, grid: &Grid, from: CellPos, to: CellPos, max_nodes: u32) -> Option<Route> {
        let (width, height) = (grid.width(), grid.height());
        if !grid.is_walkable(to) || from.x >= width || from.y >= height {
            return None;
        }
        if from == to {
            return Some(Route::of(core::iter::empty(), to));
        }
        let wu = usize::from(width);
        let hu = usize::from(height);
        let cells = wu * hu;
        if cells > (1usize << H_SHIFT) {
            return None;
        }
        if self.nodes.len() < cells {
            self.nodes.resize(cells, Node::default());
        }
        self.next_stamp();
        let stamp = self.stamp;
        let inv_w = (1u64 << 40).div_ceil(wu as u64);
        let cells_bytes = grid.cells();
        let nodes = &mut self.nodes[..cells];
        let open = &mut self.open;
        open.clear();
        let start = usize::from(from.y) * wu + usize::from(from.x);
        nodes[start] = Node {
            g: 0,
            stamp,
            parent: NO_PARENT,
        };
        let estimate = octile_cost(from, to);
        open.push(pack_key(estimate, estimate, start));
        let mut expanded = 0u32;
        let goal = usize::from(to.y) * wu + usize::from(to.x);
        let mut reached = false;
        while let Some(key) = open.pop() {
            let at_index = (key & INDEX_MASK) as usize;
            let node = nodes[at_index];
            if node.parent & CLOSED != 0 {
                continue;
            }
            if at_index == goal {
                reached = true;
                break;
            }
            if expanded >= max_nodes {
                break;
            }
            expanded += 1;
            nodes[at_index].parent = node.parent | CLOSED;
            let cy = ((at_index as u64 * inv_w) >> 40) as usize;
            let cx = at_index - cy * wu;
            let g_base = u32::from(node.g);
            let interior = cx > 0 && cx + 1 < wu && cy > 0 && cy + 1 < hu;
            let (n_ok, e_ok, s_ok, w_ok) = if interior {
                (
                    cells_bytes[at_index - wu] & CellFlags::NOT_WALKABLE == 0,
                    cells_bytes[at_index + 1] & CellFlags::NOT_WALKABLE == 0,
                    cells_bytes[at_index + wu] & CellFlags::NOT_WALKABLE == 0,
                    cells_bytes[at_index - 1] & CellFlags::NOT_WALKABLE == 0,
                )
            } else {
                (
                    cy > 0 && cells_bytes[at_index - wu] & CellFlags::NOT_WALKABLE == 0,
                    cx + 1 < wu && cells_bytes[at_index + 1] & CellFlags::NOT_WALKABLE == 0,
                    cy + 1 < hu && cells_bytes[at_index + wu] & CellFlags::NOT_WALKABLE == 0,
                    cx > 0 && cells_bytes[at_index - 1] & CellFlags::NOT_WALKABLE == 0,
                )
            };
            macro_rules! relax {
                ($next_idx:expr, $nx:expr, $ny:expr, $dir:expr, $cost:expr) => {
                    let g = g_base + $cost;
                    if let Ok(g16) = u16::try_from(g) {
                        let next_index = $next_idx;
                        let seen = nodes[next_index];
                        if seen.stamp != stamp || (seen.parent & CLOSED == 0 && seen.g > g16) {
                            nodes[next_index] = Node {
                                g: g16,
                                stamp,
                                parent: $dir,
                            };
                            let h = octile_cost(CellPos::new($nx as u16, $ny as u16), to);
                            open.push(pack_key(g + h, h, next_index));
                        }
                    }
                };
            }
            if n_ok {
                relax!(at_index - wu, cx, cy - 1, 0, STRAIGHT);
            }
            if e_ok {
                relax!(at_index + 1, cx + 1, cy, 1, STRAIGHT);
            }
            if s_ok {
                relax!(at_index + wu, cx, cy + 1, 2, STRAIGHT);
            }
            if w_ok {
                relax!(at_index - 1, cx - 1, cy, 3, STRAIGHT);
            }
            if e_ok && n_ok && cells_bytes[at_index - wu + 1] & CellFlags::NOT_WALKABLE == 0 {
                relax!(at_index - wu + 1, cx + 1, cy - 1, 4, DIAGONAL);
            }
            if e_ok && s_ok && cells_bytes[at_index + wu + 1] & CellFlags::NOT_WALKABLE == 0 {
                relax!(at_index + wu + 1, cx + 1, cy + 1, 5, DIAGONAL);
            }
            if w_ok && s_ok && cells_bytes[at_index + wu - 1] & CellFlags::NOT_WALKABLE == 0 {
                relax!(at_index + wu - 1, cx - 1, cy + 1, 6, DIAGONAL);
            }
            if w_ok && n_ok && cells_bytes[at_index - wu - 1] & CellFlags::NOT_WALKABLE == 0 {
                relax!(at_index - wu - 1, cx - 1, cy - 1, 7, DIAGONAL);
            }
        }
        self.stats.expanded += u64::from(expanded);
        if !reached {
            return None;
        }
        // Back from the goal to the start, then the first steps forward.
        self.back.clear();
        let mut at = to;
        loop {
            let parent = self.nodes[usize::from(at.y) * wu + usize::from(at.x)].parent & !CLOSED;
            if parent == NO_PARENT {
                break;
            }
            self.back.push(parent);
            let (dx, dy) = DIRECTIONS[usize::from(parent)];
            at = CellPos::new(
                at.x.wrapping_add_signed(-i16::from(dx)),
                at.y.wrapping_add_signed(-i16::from(dy)),
            );
        }
        Some(Route::of(self.back.iter().rev().copied(), to))
    }

    /// Whether a walker can go from `from` to `to` on `grid` by a way costing at most `max_cost` (10 a straight
    /// step, 14 a diagonal), expanding at most [`MAX_NODES`] cells: the walk check's wall test
    /// (`docs/spec/world/movement.md` §2.8). Outside the tick's budget (one per accepted-looking walk, bounded by its
    /// length) and the AI's statistics.
    ///
    /// The steps are the path's, but for corners: a diagonal step needs its cell walkable and *one* of the two cells
    /// beside it, not both, so a walker may cut a corner (what a client drawing a straight line between two points
    /// does) but not slip between two blocked cells that touch at a corner. `from` itself need not be walkable (where
    /// the server expects the client may be rounded onto a wall's edge).
    pub fn walkable_within(&mut self, grid: &Grid, from: CellPos, to: CellPos, max_cost: u32) -> Reach {
        let (width, height) = (grid.width(), grid.height());
        if !grid.is_walkable(to) || from.x >= width || from.y >= height {
            return Reach::Unreachable;
        }
        if from == to {
            return Reach::Reached;
        }
        if octile_cost(from, to) > max_cost {
            return Reach::Unreachable;
        }
        let wu = usize::from(width);
        let cells = wu * usize::from(height);
        if cells > (1usize << H_SHIFT) {
            return Reach::Unreachable;
        }
        if self.nodes.len() < cells {
            self.nodes.resize(cells, Node::default());
        }
        self.next_stamp();
        let stamp = self.stamp;
        // Costs stay below `max_cost + 14`, and `g` is a `u16`.
        let max_cost = max_cost.min(u32::from(u16::MAX) - DIAGONAL);
        let nodes = &mut self.nodes[..cells];
        let open = &mut self.open;
        open.clear();
        let index = |cell: CellPos| usize::from(cell.y) * wu + usize::from(cell.x);
        nodes[index(from)] = Node {
            g: 0,
            stamp,
            parent: NO_PARENT,
        };
        let estimate = octile_cost(from, to);
        open.push(pack_key(estimate, estimate, index(from)));
        let mut expanded = 0u32;
        while let Some(key) = open.pop() {
            let at_index = (key & INDEX_MASK) as usize;
            let node = nodes[at_index];
            if node.parent & CLOSED != 0 {
                continue;
            }
            // The estimate never overstates: once the cheapest open cell costs more than allowed, all do.
            if (key >> F_SHIFT) as u32 > max_cost {
                return Reach::Unreachable;
            }
            if at_index == index(to) {
                return Reach::Reached;
            }
            if expanded >= MAX_NODES {
                return Reach::GaveUp;
            }
            expanded += 1;
            nodes[at_index].parent = node.parent | CLOSED;
            let at = CellPos::new((at_index % wu) as u16, (at_index / wu) as u16);
            for dir in 0..DIRECTIONS.len() {
                let Some(next) = neighbour(at, dir, width, height) else {
                    continue;
                };
                if !grid.is_walkable(next) {
                    continue;
                }
                let cost = if dir >= 4 {
                    // A diagonal: one of the straight cells beside it is enough.
                    let beside_x = grid.is_walkable(CellPos::new(next.x, at.y));
                    let beside_y = grid.is_walkable(CellPos::new(at.x, next.y));
                    if !beside_x && !beside_y {
                        continue;
                    }
                    DIAGONAL
                } else {
                    STRAIGHT
                };
                let g = u32::from(node.g) + cost;
                let h = octile_cost(next, to);
                if g + h > max_cost {
                    continue;
                }
                let g16 = g as u16;
                let next_index = index(next);
                let seen = nodes[next_index];
                if seen.stamp != stamp || (seen.parent & CLOSED == 0 && seen.g > g16) {
                    nodes[next_index] = Node {
                        g: g16,
                        stamp,
                        parent: dir as u8,
                    };
                    open.push(pack_key(g + h, h, next_index));
                }
            }
        }
        Reach::Unreachable
    }

    /// A stamp no cell holds yet; the cells are cleared when the stamps wrap around.
    fn next_stamp(&mut self) {
        self.stamp = self.stamp.wrapping_add(1);
        if self.stamp == 0 {
            self.nodes.fill(Node::default());
            self.stamp = 1;
        }
    }
}

/// The cell `route` would leave a walker on after at most `steps` steps from `from`, with the steps taken.
#[must_use]
pub fn walk(route: &mut Route, grid: &Grid, from: CellPos, steps: u8) -> CellPos {
    let mut cell = from;
    for _ in 0..steps {
        let Some(next) = route.next(grid, cell) else {
            break;
        };
        cell = next;
    }
    cell
}

#[cfg(test)]
mod tests {
    use super::{
        CLOSED, CellFlags, CellPos, DIAGONAL, DIRECTIONS, Grid, MAX_NODES, MinHeap4, NO_PARENT, Node, PathFinder,
        Route, STRAIGHT, octile_cost, pack_key,
    };
    use crate::rng::Rng;
    use core::cmp::Reverse;
    use std::collections::BinaryHeap;

    /// The heap pops exactly what the standard one does, ties (many equal keys) included, across interleaved pushes
    /// and pops.
    #[test]
    fn the_four_ary_heap_pops_in_the_standard_heaps_order() {
        let mut rng = Rng::seeded(0x4ea9);
        let mut heap = MinHeap4::default();
        let mut reference = BinaryHeap::new();
        for round in 0..200 {
            heap.clear();
            reference.clear();
            // Few distinct values in some rounds, so most keys tie.
            let spread = [4, 64, 1 << 20][round % 3];
            for _ in 0..2000 {
                if rng.next_u64().is_multiple_of(3) {
                    assert_eq!(heap.pop(), reference.pop().map(|Reverse(key)| key));
                } else {
                    let f = (rng.next_u64() % spread) as u32;
                    let h = (rng.next_u64() % spread.min(1 << 19)) as u32;
                    let index = (rng.next_u64() % spread) as usize;
                    let key = pack_key(f, h, index);
                    heap.push(key);
                    reference.push(Reverse(key));
                }
            }
            while let Some(Reverse(key)) = reference.pop() {
                assert_eq!(heap.pop(), Some(key));
            }
            assert_eq!(heap.pop(), None);
        }
    }

    /// The search before the performance pass, kept as it was (the standard heap of `(f, h, index)`, the neighbours
    /// in [`DIRECTIONS`] order): the reference the faster search must match route for route. Also the cells it
    /// expanded.
    fn reference_run(grid: &Grid, from: CellPos, to: CellPos, max_nodes: u32) -> (Option<Route>, u32) {
        let (width, height) = (grid.width(), grid.height());
        if !grid.is_walkable(to) || from.x >= width || from.y >= height {
            return (None, 0);
        }
        if from == to {
            return (Some(Route::of(core::iter::empty(), to)), 0);
        }
        let cells = usize::from(width) * usize::from(height);
        let mut nodes = vec![Node::default(); cells];
        let stamp = 1;
        let index = |cell: CellPos| usize::from(cell.y) * usize::from(width) + usize::from(cell.x);
        let cell_of = |index: u32| {
            let index = index as usize;
            CellPos::new((index % usize::from(width)) as u16, (index / usize::from(width)) as u16)
        };
        let cells_bytes = grid.cells();
        let (w, h) = (i32::from(width), i32::from(height));
        let open = |x: i32, y: i32| {
            x >= 0
                && y >= 0
                && x < w
                && y < h
                && cells_bytes
                    .get((y * w + x) as usize)
                    .is_some_and(|&flags| flags & CellFlags::NOT_WALKABLE == 0)
        };
        let mut heap = BinaryHeap::new();
        let start = index(from);
        nodes[start] = Node {
            g: 0,
            stamp,
            parent: NO_PARENT,
        };
        let estimate = octile_cost(from, to);
        heap.push(Reverse((estimate, estimate, start as u32)));
        let mut expanded = 0u32;
        let goal = index(to);
        let mut reached = false;
        while let Some(Reverse((_, _, at))) = heap.pop() {
            let at_index = at as usize;
            let node = nodes[at_index];
            if node.parent & CLOSED != 0 {
                continue;
            }
            if at_index == goal {
                reached = true;
                break;
            }
            if expanded >= max_nodes {
                break;
            }
            expanded += 1;
            nodes[at_index].parent |= CLOSED;
            let cell = cell_of(at);
            let (cx, cy) = (i32::from(cell.x), i32::from(cell.y));
            let straight = [open(cx, cy - 1), open(cx + 1, cy), open(cx, cy + 1), open(cx - 1, cy)];
            for (dir, &(dx, dy)) in DIRECTIONS.iter().enumerate() {
                let allowed = match dir {
                    0..=3 => straight[dir],
                    _ => {
                        let side_x = if dx > 0 { straight[1] } else { straight[3] };
                        let side_y = if dy > 0 { straight[2] } else { straight[0] };
                        side_x && side_y && open(cx + i32::from(dx), cy + i32::from(dy))
                    }
                };
                if !allowed {
                    continue;
                }
                let next = CellPos::new((cx + i32::from(dx)) as u16, (cy + i32::from(dy)) as u16);
                let next_index = index(next);
                let cost = if dir >= 4 { DIAGONAL } else { STRAIGHT };
                let g = u32::from(node.g) + cost;
                let Ok(g16) = u16::try_from(g) else {
                    continue;
                };
                let seen = nodes[next_index];
                if seen.stamp == stamp && (seen.parent & CLOSED != 0 || seen.g <= g16) {
                    continue;
                }
                nodes[next_index] = Node {
                    g: g16,
                    stamp,
                    parent: dir as u8,
                };
                let h = octile_cost(next, to);
                heap.push(Reverse((g + h, h, next_index as u32)));
            }
        }
        if !reached {
            return (None, expanded);
        }
        let mut back = Vec::new();
        let mut at = to;
        loop {
            let parent = nodes[index(at)].parent & !CLOSED;
            if parent == NO_PARENT {
                break;
            }
            back.push(parent);
            let (dx, dy) = DIRECTIONS[usize::from(parent)];
            at = CellPos::new(
                at.x.wrapping_add_signed(-i16::from(dx)),
                at.y.wrapping_add_signed(-i16::from(dy)),
            );
        }
        (Some(Route::of(back.iter().rev().copied(), to)), expanded)
    }

    /// A seeded random grid of `width × height` with about `walls` percent of its cells blocked.
    fn random_grid(rng: &mut Rng, width: u16, height: u16, walls: u64) -> Grid {
        let rows: Vec<String> = (0..height)
            .map(|_| {
                (0..width)
                    .map(|_| if rng.next_u64() % 100 < walls { '#' } else { '.' })
                    .collect()
            })
            .collect();
        Grid::from_text(&rows.join("\n")).expect("a drawn grid")
    }

    /// On seeded random grids (sizes, wall densities, node caps), the search gives the very route the search before
    /// the performance pass gave, and expands as many cells; one finder is reused throughout, as a shard's is.
    #[test]
    fn the_search_finds_the_same_routes_as_before_the_performance_pass() {
        let mut rng = Rng::seeded(0x0a57a2);
        let mut finder = PathFinder::new();
        let (mut found, mut not_found) = (0, 0);
        for _ in 0..120 {
            let width = 2 + (rng.next_u64() % 90) as u16;
            let height = 2 + (rng.next_u64() % 90) as u16;
            let walls = rng.next_u64() % 45;
            let grid = random_grid(&mut rng, width, height, walls);
            for _ in 0..40 {
                let from = CellPos::new(
                    (rng.next_u64() % u64::from(width)) as u16,
                    (rng.next_u64() % u64::from(height)) as u16,
                );
                let to = CellPos::new(
                    (rng.next_u64() % u64::from(width)) as u16,
                    (rng.next_u64() % u64::from(height)) as u16,
                );
                let cap = [MAX_NODES, 200, 30][(rng.next_u64() % 3) as usize];
                let (expected, expected_expanded) = reference_run(&grid, from, to, cap);
                let before = finder.stats().expanded;
                let got = finder.run(&grid, from, to, cap);
                assert_eq!(
                    got, expected,
                    "{width}×{height}, {walls}% walls, {from:?} → {to:?}, cap {cap}"
                );
                assert_eq!(finder.stats().expanded - before, u64::from(expected_expanded));
                if got.is_some() {
                    found += 1;
                } else {
                    not_found += 1;
                }
            }
        }
        // Both outcomes are well covered.
        assert!(found > 1000 && not_found > 1000, "found {found}, not found {not_found}");
    }
}
