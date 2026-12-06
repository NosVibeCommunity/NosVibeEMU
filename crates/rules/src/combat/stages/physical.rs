//! Stages 7 to 9: the physical damage `N`, the hidden defence, morale (`damage.md` §2.7–§2.10).

/// `N = max(0, G − V)` (the reference server, the guides, V1).
#[must_use]
pub const fn physical(base: i32, defence: i32) -> i32 {
    let difference = base.saturating_sub(defence);
    if difference > 0 { difference } else { 0 }
}

/// The physical damage less a monster's hidden defence, never below 0 (owner: right after the crit; V1 5:19).
#[must_use]
pub const fn less_hidden_defence(physical: i32, hidden: i32) -> i32 {
    let rest = physical.saturating_sub(hidden);
    if rest > 0 { rest } else { 0 }
}

/// Morale `M = (level + morale) of the attacker − (level + morale) of the target`, may be negative (every source).
#[must_use]
pub const fn morale(attacker_level: i32, attacker_morale: i32, target_level: i32, target_morale: i32) -> i32 {
    attacker_level
        .saturating_add(attacker_morale)
        .saturating_sub(target_level.saturating_add(target_morale))
}

/// One side's term of the morale, `level + morale`, or 0 when it does not count: a side under `morale.no_effect`, or
/// the target under the attacker's `morale.ignore_target` (`damage.md` §2.10). Step 0 reads the same terms.
#[must_use]
pub const fn morale_side(level: i32, morale: i32, counts: bool) -> i32 {
    if counts { level.saturating_add(morale) } else { 0 }
}
