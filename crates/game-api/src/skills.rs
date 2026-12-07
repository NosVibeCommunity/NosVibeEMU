//! What a character knows of skills, as every system reads it (council P7A N6, N7): the class's base skills (always
//! known, never stored), whether a skill is known, and the class points. The combat system (casts, `ski`), the shops
//! system (the skill shop's checks) and the rewards system (`lev`) share these, so a basic skill is known and the
//! class points are the same number everywhere.

use content::{SkillDef, SkillKind};
use ids::{Class, SkillVnum};
use world::Player;

/// The two base skills of a class: the basic attack and the second base skill.
///
/// Source: reference server, the skill list generator (`200 + 20 × class` and `201 + 20 × class`; a martial artist's
/// are 1525 and 1529).
#[must_use]
pub const fn base_skills(class: Class) -> (u16, u16) {
    match class {
        Class::MartialArtist => (1525, 1529),
        other => {
            let code = other.code() as u16;
            (200 + 20 * code, 201 + 20 * code)
        }
    }
}

/// Whether `player` knows `skill`: learned, or one of its class's two base skills (always known: plan D89, a row
/// saved before skills were saved has none learned).
///
/// Source: reference server, the character's skills (the base skills are added at creation and at each class change,
/// so they are always among them).
#[must_use]
pub fn knows(player: &Player, skill: SkillVnum) -> bool {
    let (base, base_2) = base_skills(player.appearance.class);
    skill.get() == base || skill.get() == base_2 || player.progress().knows(skill)
}

/// The class points `player` has: `40` for a class other than the adventurer, plus `2` per job level, less the
/// `cp_cost` of every learned skill that is not passive (`def` gives a skill's definition; a skill the content lacks
/// costs nothing).
///
/// Source: reference server, the player's class points (`(class > 0 ? 40 : 0) + job level × 2 − Σ CP cost of the
/// non-passive skills`).
pub fn class_points<'d>(player: &Player, def: impl Fn(SkillVnum) -> Option<&'d SkillDef>) -> i64 {
    let costs = player
        .progress()
        .skills()
        .iter()
        .filter_map(|&skill| def(skill))
        .filter(|def| def.kind != SkillKind::Passive)
        .map(|def| def.cp_cost);
    class_points_of(player.appearance.class, player.levels.job, costs)
}

/// The formula of [`class_points`]: `40` for a class other than the adventurer, plus `2` per job level, less the
/// costs given.
#[must_use]
pub fn class_points_of(class: Class, job_level: u8, cp_costs: impl IntoIterator<Item = u8>) -> i64 {
    let max = if class == Class::Adventurer { 0 } else { 40 } + 2 * i64::from(job_level);
    max - cp_costs.into_iter().map(i64::from).sum::<i64>()
}
