//! Positions on a map's grid: distances, reach, and the arithmetic of the walk check
//! (`docs/spec/world/movement.md`).
//!
//! The reference server computes these in floating point; here everything is integer arithmetic with the same
//! results (exact comparisons of squares instead of square roots), so a run never depends on rounding of the
//! machine. Shared by movement (the walk check), portals (a portal within reach) and combat (ranges, areas).

use content::{CellPos, WalkRules};

/// The square of the straight-line distance between two cells.
///
/// Source: reference server, position extensions (its distance is `sqrt(dx² + dy²)`).
#[must_use]
pub const fn distance_squared(a: CellPos, b: CellPos) -> u64 {
    let dx = a.x.abs_diff(b.x) as u64;
    let dy = a.y.abs_diff(b.y) as u64;
    dx * dx + dy * dy
}

/// The distance between two cells as the reference server measures ranges (skills, areas, monster attacks): the
/// octile distance, rounded down.
///
/// Source: reference server, position distance (`min × √2 + max − min`, truncated).
#[must_use]
pub fn octile_distance(a: CellPos, b: CellPos) -> u32 {
    let (dx, dy) = (u64::from(a.x.abs_diff(b.x)), u64::from(a.y.abs_diff(b.y)));
    let (low, high) = if dx < dy { (dx, dy) } else { (dy, dx) };
    // √2 to nine places, in integers: exact enough for any distance on a grid of `u16` sides.
    u32::try_from(low * 1_414_213_562 / 1_000_000_000 + high - low).unwrap_or(u32::MAX)
}

/// Whether `b` lies at most `reach` cells from `a` on each axis: inside the square of side `2 × reach + 1` around `a`.
///
/// Source: reference server, portal request handler (a portal is found when the player stands within one cell of
/// it on both axes).
#[must_use]
pub const fn within_reach(a: CellPos, b: CellPos, reach: u16) -> bool {
    a.x.abs_diff(b.x) <= reach && a.y.abs_diff(b.y) <= reach
}

/// The speed the walk arithmetic uses: a speed of 0 counts as 1, so nothing divides by zero.
///
/// Source: reference server, walk handler.
#[must_use]
pub const fn walk_speed(speed: u8) -> u64 {
    if speed == 0 { 1 } else { speed as u64 }
}

/// How far a walk's target may lie from where the server expects the client, in tenths of a cell: the world
/// settings' base distance, plus a share per point of speed, plus a margin on a vehicle.
///
/// Source: reference server, walk handler (`speed × 0.4 + 3 + 2`, plus 3 on a vehicle; refused only when the
/// distance is *above* it, so a target exactly at the limit is accepted).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalkTolerance {
    tenths: u64,
}

impl WalkTolerance {
    /// The tolerance of a player at `speed` ([`walk_speed`]) under the world settings' walk rules.
    #[must_use]
    pub const fn new(rules: WalkRules, speed: u8, on_vehicle: bool) -> Self {
        let vehicle = if on_vehicle { rules.vehicle_margin as u64 } else { 0 };
        Self {
            tenths: (rules.base_distance as u64 + vehicle) * 10
                + walk_speed(speed) * rules.distance_per_10_speed as u64,
        }
    }

    /// The farthest distance allowed, in tenths of a cell.
    #[must_use]
    pub const fn tenths(self) -> u64 {
        self.tenths
    }

    /// Whether a walk from `from` (where the client is expected) to `to` stays within the tolerance: the distance
    /// is at most the limit, compared as squares (`100 × d² ≤ tenths²`), which is exact.
    #[must_use]
    pub const fn allows(self, from: CellPos, to: CellPos) -> bool {
        // At most 100 × 2 × 65535² and (10 × 3 × 65535 + 255 × 65535)², both far below `u128::MAX`.
        100 * distance_squared(from, to) as u128 <= self.tenths as u128 * self.tenths as u128
    }
}

/// How long a walk from `from` to `to` lasts at `speed` ([`walk_speed`]), in milliseconds, rounded down: its length
/// in cells times `cell_ms_at_speed_1`, divided by the speed.
///
/// Source: reference server, walk handler (`distance / speed × 2.5` seconds; the world settings hold the 2500 ms).
#[must_use]
pub const fn walk_duration_ms(from: CellPos, to: CellPos, speed: u8, cell_ms_at_speed_1: u32) -> u64 {
    // ⌊√(d² × c²)⌋ = ⌊d × c⌋, and ⌊⌊x⌋ / s⌋ = ⌊x / s⌋ for a whole `s`: exact. At most 2 × 65535² × (2³² - 1)², below
    // `u128::MAX`; the quotient is below 2⁶⁴ (√2 × 65535 × (2³² - 1) < 2⁴⁹).
    let cell = cell_ms_at_speed_1 as u128;
    let length = (distance_squared(from, to) as u128 * cell * cell).isqrt();
    (length / walk_speed(speed) as u128) as u64
}

/// How much faster than its speed a player may walk for as long as it likes, in percent: the walk budget charges
/// each walk `100 / (100 + this)` of its length in time ([`WalkBudget`]).
///
/// Source: here (`docs/spec/world/movement.md` §2.7). Insurance against a client that walks a little faster than the
/// reference server's `2.5 s per cell at speed 1`; to confirm in the owner's play test (open question 7).
pub const WALK_RATE_SLACK_PERCENT: u64 = 20;

/// How far ahead of the clock the walk budget may run beyond two tolerance lengths, in milliseconds: walks bunched by
/// the network (a stall, then several at once) and a client that sends its next walk before the last one ends.
///
/// Source: here (`docs/spec/world/movement.md` §2.7; open question 7).
pub const WALK_BURST_MS: u64 = 1000;

/// The movement budget of a walker: how far ahead of the clock its accepted walks may run.
///
/// Every accepted walk is charged its length in time ([`walk_duration_ms`], made shorter by
/// [`WALK_RATE_SLACK_PERCENT`]), back to back from the first since the budget last started: the time they end
/// together is what the player owes. A walk is accepted while that end stays at most the allowance after the time
/// it arrives: two walks of the tolerance's length (the one the client is still on, the one it sends) plus
/// [`WALK_BURST_MS`]. Short walks in a row gain nothing: what they cover together is what the speed allows in the
/// time they took, plus the allowance, once.
///
/// Source: here (`docs/spec/world/movement.md` §2.7); the length of a walk in time is the reference server's.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WalkBudget {
    allowance_ms: u64,
}

impl WalkBudget {
    /// The budget of a player at `speed` ([`walk_speed`]) whose walks are allowed `tolerance`, a cell lasting
    /// `cell_ms_at_speed_1` at speed 1.
    #[must_use]
    pub const fn new(tolerance: WalkTolerance, speed: u8, cell_ms_at_speed_1: u32) -> Self {
        // Two tolerance lengths in time: tenths × cell ms / (10 × speed), rounded down.
        let tolerance_ms = tolerance.tenths * cell_ms_at_speed_1 as u64 / (10 * walk_speed(speed));
        Self {
            allowance_ms: 2 * tolerance_ms + WALK_BURST_MS,
        }
    }

    /// How far ahead of the clock the walks may run, in milliseconds.
    #[must_use]
    pub const fn allowance_ms(self) -> u64 {
        self.allowance_ms
    }

    /// What a walk lasting `walk_ms` at the player's speed is charged: shorter by [`WALK_RATE_SLACK_PERCENT`],
    /// rounded down.
    #[must_use]
    pub const fn charge_ms(walk_ms: u64) -> u64 {
        walk_ms * 100 / (100 + WALK_RATE_SLACK_PERCENT)
    }

    /// The new end of what the player owes when a walk lasting `walk_ms` arrives at `now_ms`, the walks before it
    /// owing until `owed_until_ms` (`now_ms` or earlier for a budget just started): the walk is charged from that
    /// end, or from now when it is past. `None` when that end lies more than the allowance after now: the walk is
    /// refused, and nothing is charged.
    #[must_use]
    pub const fn charge(self, now_ms: u64, owed_until_ms: u64, walk_ms: u64) -> Option<u64> {
        let start = if owed_until_ms > now_ms { owed_until_ms } else { now_ms };
        let end = start.saturating_add(Self::charge_ms(walk_ms));
        if end - now_ms <= self.allowance_ms {
            Some(end)
        } else {
            None
        }
    }
}

/// The longest way, in the path search's costs (10 a straight step, 14 a diagonal: tenths of a cell), a walk may
/// take from where the distance is measured to its target: √2 × the tolerance, rounded up to 3 / 2. Any target
/// within the tolerance that one corner hides is reached by an L-shaped way at most that long (the two legs of a
/// right triangle add up to at most √2 × its long side).
///
/// Source: here (`docs/spec/world/movement.md` §2.8).
#[must_use]
pub const fn walk_path_limit(tolerance: WalkTolerance) -> u32 {
    let limit = tolerance.tenths * 3 / 2;
    if limit > u32::MAX as u64 {
        u32::MAX
    } else {
        limit as u32
    }
}

/// Where the client is expected `elapsed_ms` into a walk of `duration_ms` from `from` to `to`: on each axis
/// `from + (to - from) × elapsed / duration`, rounded to the nearest cell, a half to the even one. On `to` once the
/// walk is over, and for a walk that takes no time.
///
/// Source: reference server, walk handler (the expected client-side position: the ratio of the time since the walk
/// started to its length, and a conversion to a 16-bit number, which rounds a half to even).
#[must_use]
pub const fn expected_cell(from: CellPos, to: CellPos, elapsed_ms: u64, duration_ms: u64) -> CellPos {
    if elapsed_ms >= duration_ms {
        return to;
    }
    CellPos::new(
        between(from.x, to.x, elapsed_ms, duration_ms),
        between(from.y, to.y, elapsed_ms, duration_ms),
    )
}

/// `(from × (duration - elapsed) + to × elapsed) / duration`, rounded half to even; `elapsed < duration`.
const fn between(from: u16, to: u16, elapsed: u64, duration: u64) -> u16 {
    let (elapsed, duration) = (elapsed as u128, duration as u128);
    let sum = from as u128 * (duration - elapsed) + to as u128 * elapsed;
    let (whole, rest) = (sum / duration, sum % duration);
    let twice = 2 * rest;
    let up = twice > duration || (twice == duration && whole % 2 == 1);
    // A weighted mean of two `u16`s, so at most `u16::MAX`, rounded up at most to the larger of the two.
    (whole + up as u128) as u16
}

/// Where a pull moves `target`: to the cell `cells` cells from `caster` on the way to it (each coordinate
/// `caster − cells × (caster − target) / distance`, the octile distance, the division truncated), when every cell of
/// the line from the target to it is walkable. `None` when the target stands within `cells` already, or the line is
/// blocked.
///
/// Source: reference server, the "draws enemies" effect (40.2: a target within the cells stays; the line walked with
/// Bresenham's steps from the target, any blocked cell cancelling the pull).
#[must_use]
pub fn pulled_to(caster: CellPos, target: CellPos, cells: u32, walkable: impl Fn(CellPos) -> bool) -> Option<CellPos> {
    let distance = octile_distance(caster, target);
    if distance <= cells {
        return None;
    }
    let end = towards(caster, target, i64::from(cells), distance);
    let mut clear = true;
    let last = line(target, end, |cell| {
        clear = cell.is_some_and(&walkable);
        clear
    });
    clear.then_some(last).flatten()
}

/// Where a push moves `target`: away from `caster`, `cells` cells further on the line through both (each coordinate
/// `caster − (distance + cells) × (caster − target) / distance`), stopping at the last walkable cell. `None` when the
/// two share a cell (the reference turns to the caster's facing then: not modelled) or the target cannot move.
///
/// Source: reference server, the push away from the sender (40.1: the line walked with Bresenham's steps from the
/// target, a blocked cell stopping it on the one before).
#[must_use]
pub fn pushed_to(caster: CellPos, target: CellPos, cells: u32, walkable: impl Fn(CellPos) -> bool) -> Option<CellPos> {
    let distance = octile_distance(caster, target);
    if distance == 0 {
        return None;
    }
    let end = towards(caster, target, i64::from(distance) + i64::from(cells), distance);
    let mut reached = None;
    line(target, end, |cell| match cell.filter(|&cell| walkable(cell)) {
        Some(cell) => {
            reached = Some(cell);
            true
        }
        None => false,
    });
    reached.filter(|&cell| cell != target)
}

/// The point `caster − k × (caster − target) / distance` on each axis, the division truncated toward 0, as signed
/// numbers (it may leave the grid): `k = cells` is a pull's end, `k = distance + cells` a push's.
fn towards(caster: CellPos, target: CellPos, k: i64, distance: u32) -> (i64, i64) {
    let distance = i64::from(distance.max(1));
    let along = |from: u16, to: u16| i64::from(from) - k * (i64::from(from) - i64::from(to)) / distance;
    (along(caster.x, target.x), along(caster.y, target.y))
}

/// Walks Bresenham's line from `start` to `end`, calling `step` on each cell (`None` for a point off the grid) until
/// it returns `false` or the end is reached; the last cell `step` accepted.
fn line(start: CellPos, end: (i64, i64), mut step: impl FnMut(Option<CellPos>) -> bool) -> Option<CellPos> {
    let (mut x, mut y) = (i64::from(start.x), i64::from(start.y));
    let (dx, sx) = ((end.0 - x).abs(), if x < end.0 { 1 } else { -1 });
    let (dy, sy) = (-(end.1 - y).abs(), if y < end.1 { 1 } else { -1 });
    let mut err = dx + dy;
    let mut last = None;
    loop {
        let cell = match (u16::try_from(x), u16::try_from(y)) {
            (Ok(x), Ok(y)) => Some(CellPos::new(x, y)),
            _ => None,
        };
        if !step(cell) {
            return last;
        }
        last = cell;
        if (x, y) == end {
            return last;
        }
        let e2 = 2 * err;
        if e2 >= dy {
            err += dy;
            x += sx;
        }
        if e2 <= dx {
            err += dx;
            y += sy;
        }
    }
}
