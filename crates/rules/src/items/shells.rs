//! Shells: the draw of a shell's lines (identification, the game masters' `item.shell`, a rarity roll that gives a
//! shell), and the shell upgrade's rules on lines (`docs/spec/upgrades/shells.md`).
//!
//! Sources: reference server, its shell generation (each line of the draw table's categories in order: a line below
//! 100 % may be left out, an option not on the shell yet drawn by weight, a value `⌊uniform(least × level, most ×
//! level) / 100⌋`, at least 1); the second reference server, its shell upgrade (line weights 0 to 2, the most total
//! weight `2 × (highest grade + 1)`, one weighted line per category).

use content::{ShellCategory, ShellDraw, ShellGrade, ShellOptionDef, Shells};
use ids::ShellOptionId;

/// A drawn shell line.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Drawn {
    /// The grade its value was drawn at.
    pub grade: ShellGrade,
    /// The option.
    pub option: ShellOptionId,
    /// The value.
    pub value: i32,
}

/// The options a line of `category` may draw at `grade`, with their weights: the grade's options of the side when a
/// grade is forced (`forced`, each weight 1), else the category's own; only those with a range at `grade` and a weight.
fn candidates<'s>(
    shells: &'s Shells,
    category: &'s ShellCategory,
    armor: bool,
    grade: ShellGrade,
    forced: bool,
) -> impl Iterator<Item = (&'s ShellOptionDef, u32)> + 's {
    let of_grade = forced.then(|| shells.options_for(grade, armor).map(|option| (option, 1)));
    let of_category = (!forced).then(|| {
        category
            .options
            .iter()
            .filter_map(|&(id, weight)| Some((shells.option(id)?, weight)))
    });
    of_grade
        .into_iter()
        .flatten()
        .chain(of_category.into_iter().flatten())
        .filter(move |(option, weight)| *weight > 0 && option.range(grade).is_some())
}

/// Whether some line of `draw` can draw an option (a grade forced on a side without options of it draws nothing).
#[must_use]
pub fn drawable(shells: &Shells, draw: &ShellDraw, armor: bool, grade: Option<ShellGrade>) -> bool {
    draw.lines.iter().any(|&category| {
        shells.categories().get(usize::from(category)).is_some_and(|category| {
            candidates(
                shells,
                category,
                armor,
                grade.unwrap_or(category.grade),
                grade.is_some(),
            )
            .next()
            .is_some()
        })
    })
}

/// A line's value at a shell level from its range (a level-100 shell's): `⌊uniform(least × level, most × level) /
/// 100⌋`, at least 1. One number is drawn, none when the range is a single value.
pub fn value([least, most]: [i32; 2], level: u16, below: &mut dyn FnMut(u64) -> u64) -> i32 {
    let (low, high) = (i64::from(least) * i64::from(level), i64::from(most) * i64::from(level));
    let span = u64::try_from(high - low).unwrap_or(0);
    let drawn = if span == 0 {
        0
    } else {
        span.checked_add(1).map_or(0, &mut *below)
    };
    let drawn = low + i64::try_from(drawn).unwrap_or(0);
    i32::try_from(drawn.div_euclid(100)).unwrap_or(i32::MAX).max(1)
}

/// Draws a shell's lines from `draw` for a weapon or an armour (`armor`) at `level`: for each line of the table in
/// order, its chance (a number below 100, drawn only for a chance below 100), then an option not drawn yet by weight,
/// then its value ([`value`]). Each line at its category's grade, or at `grade` when one is forced (the game masters'
/// command). A line with nothing left to draw is left out.
pub fn draw(
    shells: &Shells,
    draw: &ShellDraw,
    armor: bool,
    level: u16,
    grade: Option<ShellGrade>,
    below: &mut dyn FnMut(u64) -> u64,
) -> Vec<Drawn> {
    let mut drawn: Vec<Drawn> = Vec::with_capacity(draw.lines.len());
    for (index, &category) in draw.lines.iter().enumerate() {
        let chance = draw.chances.get(index).copied().unwrap_or(100);
        if chance < 100 && below(100) >= u64::from(chance) {
            continue;
        }
        let Some(category) = shells.categories().get(usize::from(category)) else {
            continue;
        };
        let at = grade.unwrap_or(category.grade);
        let taken = |id: ShellOptionId| drawn.iter().any(|line| line.option == id);
        let open = || candidates(shells, category, armor, at, grade.is_some()).filter(|(option, _)| !taken(option.id));
        let total: u64 = open().map(|(_, weight)| u64::from(weight)).sum();
        if total == 0 {
            continue;
        }
        let mut roll = below(total);
        let Some((option, _)) = open().find(|(_, weight)| {
            let hit = roll < u64::from(*weight);
            roll = roll.saturating_sub(u64::from(*weight));
            hit
        }) else {
            continue;
        };
        let (id, Some(range)) = (option.id, option.range(at)) else {
            continue;
        };
        let value = value(range, level, below);
        drawn.push(Drawn {
            grade: at,
            option: id,
            value,
        });
    }
    drawn
}

/// The most weight one line holds.
pub const MAX_LINE_WEIGHT: u8 = 2;

/// A grade's rank for the shell upgrade: C 0, B 1, A 2, S 3. PvP lines count as C (the second reference server ranks
/// by its categories' C to S; ours keep PvP apart: `shells.md`, open question).
#[must_use]
pub const fn rank(grade: ShellGrade) -> u8 {
    match grade {
        ShellGrade::C | ShellGrade::Pvp => 0,
        ShellGrade::B => 1,
        ShellGrade::A => 2,
        ShellGrade::S => 3,
    }
}

/// The most total weight of a shell with lines of these grades: `2 × (highest rank + 1)` (C 2, B 4, A 6, S 8); 0
/// without lines.
#[must_use]
pub fn most_weight(grades: impl Iterator<Item = ShellGrade>) -> u8 {
    grades
        .map(|grade| (rank(grade) + 1) * MAX_LINE_WEIGHT)
        .max()
        .unwrap_or(0)
}

/// Whether the shell upgrade may raise line `index` of `lines` (each a grade and a weight): below the most weight
/// a line holds, and either weighted already or the only one of its grade to be (one weighted line per category).
#[must_use]
pub fn eligible(lines: &[(ShellGrade, u8)], index: usize) -> bool {
    let Some(&(grade, weight)) = lines.get(index) else {
        return false;
    };
    weight < MAX_LINE_WEIGHT
        && (weight > 0
            || !lines
                .iter()
                .any(|&(other, other_weight)| other == grade && other_weight > 0))
}

/// A line's value on the sheet: `value + weight × bonus` (the option's `upgrade_bonus`).
#[must_use]
pub fn line_value(value: i32, weight: u8, bonus: i32) -> i32 {
    value.saturating_add(i32::from(weight).saturating_mul(bonus))
}

/// The leading value of a shell's part of `e_info`, which the client shows as `(n % 10 / n / 10)`: the most total
/// weight × 10 plus the total weight (`88`: 8 of 8). 0 without lines.
#[must_use]
pub fn display(lines: &[(ShellGrade, u8)]) -> u8 {
    let most = most_weight(lines.iter().map(|&(grade, _)| grade));
    let total: u8 = lines.iter().map(|&(_, weight)| weight).sum();
    most.saturating_mul(10).saturating_add(total)
}
