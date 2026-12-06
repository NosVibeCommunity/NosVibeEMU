//! Stage 0: hit or miss (`damage.md` §2.1).
//!
//! Magic never misses (every source). Melee and ranged: `100 / π × atan(slope × gap + offset) + 50` percent, at
//! least `min_pct`, where `gap = (hit rate + weight × morale) − (dodge + weight × morale)` (the reference server's
//! curve; the formula is open: research Q-new-1). Computed in hundredths of a percent, rounded down.

use content::HitConstants;

use crate::combat::rolls::Chance;

/// The chance that a melee or ranged hit lands.
///
/// `hit` and `dodge` are the attacker's hit rate and the target's dodge against the attack kind; `morale_attacker`
/// and `morale_target` their morale (level and morale effects).
#[must_use]
pub fn hit_chance(hit: i32, dodge: i32, morale_attacker: i32, morale_target: i32, constants: &HitConstants) -> Chance {
    let weight = i64::from(constants.morale_weight);
    let gap =
        (i64::from(hit) + weight * i64::from(morale_attacker)) - (i64::from(dodge) + weight * i64::from(morale_target));
    // Integer arithmetic up to the arc tangent, whose argument is exact in f64 for every gap a sheet can hold.
    let argument = (gap as f64 * f64::from(constants.slope_per_mille) + f64::from(constants.offset_per_mille)) / 1000.0;
    let pct = 100.0 / core::f64::consts::PI * atan(argument) + 50.0;
    // Hundredths of a percent, rounded down; the float is within 0 to 100 so the cast cannot overflow.
    let points = (pct * 100.0).floor() as i32;
    Chance::basis_points(points.max(i32::from(constants.min_pct) * 100))
}

/// The arc tangent with additions, multiplications and divisions only, so every platform gives the same bits (the
/// library's `atan` may differ in its last bit between platforms; game crates are deterministic). Error below 1e-12.
#[must_use]
pub fn atan(x: f64) -> f64 {
    use core::f64::consts::{FRAC_PI_2, FRAC_PI_6};
    if x.is_nan() {
        return x;
    }
    if x < 0.0 {
        return -atan(-x);
    }
    if x > 1.0 {
        return FRAC_PI_2 - atan(1.0 / x);
    }
    // tan(π/12) = 2 − √3: above it, atan(x) = π/6 + atan((√3·x − 1) / (√3 + x)) brings the argument below it.
    const SQRT_3: f64 = 1.732_050_807_568_877_2;
    const TAN_PI_12: f64 = 0.267_949_192_431_122_7;
    let (offset, y) = if x > TAN_PI_12 {
        (FRAC_PI_6, (SQRT_3 * x - 1.0) / (SQRT_3 + x))
    } else {
        (0.0, x)
    };
    // The series y − y³/3 + y⁵/5 − ... for |y| ≤ 0.268: 12 terms leave less than 0.268²⁵ / 25.
    let square = y * y;
    let mut term = y;
    let mut sum = 0.0;
    for n in 0..12 {
        let divisor = f64::from(2 * n + 1);
        sum += if n % 2 == 0 { term / divisor } else { -term / divisor };
        term *= square;
    }
    offset + sum
}
