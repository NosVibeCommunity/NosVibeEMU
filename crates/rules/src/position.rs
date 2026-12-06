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
