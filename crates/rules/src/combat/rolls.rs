//! [`Rolls`]: every random choice of a hit, named (plan §8.3), and its three sources: [`SeededRolls`] in the game,
//! [`Forced`] for fixed answers (tests, `combat.explain`), [`Enumerate`] for every possible answer (the lab proves an
//! observed value possible or impossible).

use super::outcome::SourceRef;

/// A chance in hundredths of a percent: 0 never, 10,000 always.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Chance(u16);

impl Chance {
    /// Never.
    pub const NEVER: Self = Self(0);
    /// Always.
    pub const ALWAYS: Self = Self(Self::SCALE);
    /// The hundredths of a percent of "always".
    pub const SCALE: u16 = 10_000;

    /// A chance of `pct` percent, within 0 to 100.
    #[must_use]
    pub const fn pct(pct: i32) -> Self {
        Self::basis_points(pct.saturating_mul(100))
    }

    /// A chance of `points` hundredths of a percent, within 0 to 10,000.
    #[must_use]
    pub const fn basis_points(points: i32) -> Self {
        let points = if points < 0 {
            0
        } else if points > Self::SCALE as i32 {
            Self::SCALE as i32
        } else {
            points
        };
        Self(points as u16)
    }

    /// The hundredths of a percent.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }

    /// Never.
    #[must_use]
    pub const fn is_never(self) -> bool {
        self.0 == 0
    }

    /// Always.
    #[must_use]
    pub const fn is_always(self) -> bool {
        self.0 >= Self::SCALE
    }
}

/// The named random choices of a hit. A roll the pipeline knows the answer of (a chance of 0 or 100 %, a range of
/// one value) is still asked, so every source sees the same sequence of questions.
pub trait Rolls {
    /// Whether the hit lands.
    fn hit(&mut self, chance: Chance) -> bool;
    /// Whether it is a critical hit.
    fn crit(&mut self, chance: Chance) -> bool;
    /// The damage roll: a value in `low..=high` (`low` when `high < low`).
    fn range(&mut self, low: i32, high: i32) -> i32;
    /// Whether the proc of `source` fires (each source rolls its own, R3).
    fn proc(&mut self, source: SourceRef, chance: Chance) -> bool;
    /// The damage of a hit at or below the low-damage threshold: a value in `low..=high`.
    fn low_damage(&mut self, low: i32, high: i32) -> i32;
}

/// The rolls of the game: drawn from the shard's seeded generator, given as a function returning a number in
/// `0..bound` (`world::Rng::below`).
pub struct SeededRolls<F: FnMut(u64) -> u64> {
    below: F,
}

impl<F: FnMut(u64) -> u64> SeededRolls<F> {
    /// Rolls drawing from `below`.
    pub const fn new(below: F) -> Self {
        Self { below }
    }

    fn chance(&mut self, chance: Chance) -> bool {
        if chance.is_never() {
            return false;
        }
        if chance.is_always() {
            return true;
        }
        (self.below)(u64::from(Chance::SCALE)) < u64::from(chance.get())
    }

    fn between(&mut self, low: i32, high: i32) -> i32 {
        if high <= low {
            return low;
        }
        let span = u64::try_from(i64::from(high) - i64::from(low) + 1).unwrap_or(1);
        let offset = i64::try_from((self.below)(span)).unwrap_or(0);
        i32::try_from(i64::from(low) + offset).unwrap_or(low)
    }
}

impl<F: FnMut(u64) -> u64> Rolls for SeededRolls<F> {
    fn hit(&mut self, chance: Chance) -> bool {
        self.chance(chance)
    }

    fn crit(&mut self, chance: Chance) -> bool {
        self.chance(chance)
    }

    fn range(&mut self, low: i32, high: i32) -> i32 {
        self.between(low, high)
    }

    fn proc(&mut self, _source: SourceRef, chance: Chance) -> bool {
        self.chance(chance)
    }

    fn low_damage(&mut self, low: i32, high: i32) -> i32 {
        self.between(low, high)
    }
}

/// Which value a forced range gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Pick {
    /// The least.
    Min,
    /// The most.
    Max,
    /// The middle, rounded down (`combat.explain`'s "expected").
    Mid,
}

impl Pick {
    /// The value it picks in `low..=high`.
    #[must_use]
    pub const fn of(self, low: i32, high: i32) -> i32 {
        if high <= low {
            return low;
        }
        match self {
            Self::Min => low,
            Self::Max => high,
            Self::Mid => ((low as i64 + high as i64).div_euclid(2)) as i32,
        }
    }
}

/// Fixed answers. A chance of 0 or 100 % keeps its own answer (a magic attack never misses, a crit chance of 0
/// never crits), so a forced crit cannot make an impossible hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Forced {
    /// Hits land.
    pub hit: bool,
    /// Hits crit.
    pub crit: bool,
    /// Procs fire.
    pub procs: bool,
    /// The damage roll.
    pub range: Pick,
    /// The low-damage roll.
    pub low_damage: Pick,
}

impl Forced {
    /// The average hit: lands, no crit, no procs, the middle of every range (`combat.explain`'s default).
    pub const EXPECTED: Self = Self {
        hit: true,
        crit: false,
        procs: false,
        range: Pick::Mid,
        low_damage: Pick::Mid,
    };
    /// The least hit: lands, no crit, no procs, the least of every range.
    pub const MIN: Self = Self {
        range: Pick::Min,
        low_damage: Pick::Min,
        ..Self::EXPECTED
    };
    /// The most hit: lands, crits, procs fire, the most of every range.
    pub const MAX: Self = Self {
        crit: true,
        procs: true,
        range: Pick::Max,
        low_damage: Pick::Max,
        ..Self::EXPECTED
    };

    const fn decide(chance: Chance, wanted: bool) -> bool {
        if chance.is_never() {
            false
        } else if chance.is_always() {
            true
        } else {
            wanted
        }
    }
}

impl Rolls for Forced {
    fn hit(&mut self, chance: Chance) -> bool {
        Self::decide(chance, self.hit)
    }

    fn crit(&mut self, chance: Chance) -> bool {
        Self::decide(chance, self.crit)
    }

    fn range(&mut self, low: i32, high: i32) -> i32 {
        self.range.of(low, high)
    }

    fn proc(&mut self, _source: SourceRef, chance: Chance) -> bool {
        Self::decide(chance, self.procs)
    }

    fn low_damage(&mut self, low: i32, high: i32) -> i32 {
        self.low_damage.of(low, high)
    }
}

/// One choice point of an enumeration: the option taken and how many there are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Choice {
    taken: u32,
    count: u32,
    /// The first value of a range (0 for a yes/no question).
    low: i32,
    /// The chance of "yes" for a yes/no question, else 0.
    yes: u16,
    /// A yes/no question whose options are "yes" then "no".
    binary: bool,
}

/// Every possible answer, one run at a time: a depth-first walk of the tree of choices. Run the hit, then
/// [`Enumerate::advance`]; when it returns `false` every outcome has been seen. Each run's
/// [`Enumerate::probability`] is the chance of its path, so the lab can weigh averages and crit rates.
///
/// Allocates (its path): for tests and the lab, never the game.
#[derive(Clone, Debug, Default)]
pub struct Enumerate {
    path: Vec<Choice>,
    depth: usize,
}

impl Enumerate {
    /// A walk at its first path.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Moves to the next path; `false` when every path has been run. Call it after each run.
    pub fn advance(&mut self) -> bool {
        self.path.truncate(self.depth);
        self.depth = 0;
        while let Some(last) = self.path.last_mut() {
            if last.taken + 1 < last.count {
                last.taken += 1;
                return true;
            }
            self.path.pop();
        }
        false
    }

    /// The chance of the path just run, from 0 to 1.
    #[must_use]
    pub fn probability(&self) -> f64 {
        self.path.iter().take(self.depth).fold(1.0, |product, choice| {
            let share = if choice.binary {
                let yes = f64::from(choice.yes) / f64::from(Chance::SCALE);
                if choice.taken == 0 { yes } else { 1.0 - yes }
            } else {
                1.0 / f64::from(choice.count.max(1))
            };
            product * share
        })
    }

    /// The option of the next choice point, recording it the first time this path reaches it.
    fn choose(&mut self, fresh: Choice) -> Choice {
        let choice = match self.path.get(self.depth) {
            Some(known) => *known,
            None => {
                self.path.push(fresh);
                fresh
            }
        };
        self.depth += 1;
        choice
    }

    fn yes_no(&mut self, chance: Chance) -> bool {
        if chance.is_never() {
            return false;
        }
        if chance.is_always() {
            return true;
        }
        let choice = self.choose(Choice {
            taken: 0,
            count: 2,
            low: 0,
            yes: chance.get(),
            binary: true,
        });
        choice.taken == 0
    }

    fn between(&mut self, low: i32, high: i32) -> i32 {
        if high <= low {
            return low;
        }
        let count = u32::try_from(i64::from(high) - i64::from(low) + 1).unwrap_or(u32::MAX);
        let choice = self.choose(Choice {
            taken: 0,
            count,
            low,
            yes: 0,
            binary: false,
        });
        i32::try_from(i64::from(choice.low) + i64::from(choice.taken)).unwrap_or(high)
    }
}

impl Rolls for Enumerate {
    fn hit(&mut self, chance: Chance) -> bool {
        self.yes_no(chance)
    }

    fn crit(&mut self, chance: Chance) -> bool {
        self.yes_no(chance)
    }

    fn range(&mut self, low: i32, high: i32) -> i32 {
        self.between(low, high)
    }

    fn proc(&mut self, _source: SourceRef, chance: Chance) -> bool {
        self.yes_no(chance)
    }

    fn low_damage(&mut self, low: i32, high: i32) -> i32 {
        self.between(low, high)
    }
}
