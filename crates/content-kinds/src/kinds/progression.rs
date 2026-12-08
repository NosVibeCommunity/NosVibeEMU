//! The `progression` kind: the server's tables and constants of progress (`progression.toml`; decisions D85, D98–D100
//! of `docs/plan/phase-5.md`): experience tables and their penalty, gold, the drop penalty, rates, regeneration,
//! revive, ground items and the monsters' AI timings. Not in the client: written once from the reference server's
//! code and configuration (D69's rule: then ours). The rules that read them live in the systems (rewards, combat,
//! monsters); each value's meaning is in `docs/spec/content/format.md` §2.

use crate::kinds::names::{Name, Named};
use crate::problem::{Location, Problem, Reason};
use crate::reload::ContentKind;
use ids::Class;
use serde::{Deserialize, Serialize};

/// `progression.toml` as written.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ProgressionDoc {
    /// Experience.
    pub experience: ExperienceDoc,
    /// Gold from kills.
    pub gold: GoldDoc,
    /// The drop penalty.
    pub drops: DropRulesDoc,
    /// Rates (multipliers, 1 by default).
    #[serde(default)]
    pub rates: Rates,
    /// Regeneration of HP and MP.
    pub regeneration: RegenerationDoc,
    /// Reviving after death.
    pub revive: Revive,
    /// Items on the ground.
    pub ground: Ground,
    /// The monsters' AI timings.
    pub ai: Ai,
    /// How a group shares experience (format 6, D161 of `docs/plan/phase-8.md`).
    pub groups: GroupsDoc,
}

/// `[groups]`: how a group's members on the killer's map instance share a kill's experience (research 1 §2.6: the
/// reference's experience generation, the one reference that keeps the official formula). A member of `n` gets
/// `memberLevel × n / ΣLevels` of the kill, times `level / denominator` (`job / denominator` for job experience) of the
/// row for `n`; divided by `outside_owner_divisor` when the monster's owner (its first damager) is not in the group.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GroupsDoc {
    /// The shares' unit (120).
    pub denominator: u16,
    /// The divisor when the owner is outside the group (3).
    pub outside_owner_divisor: u8,
    /// `[[groups.share]]`: one row per member count from 2 (`{ members = 2, level = 69, job = 75 }`, `{ members = 3,
    /// level = 52, job = 60 }`).
    pub share: Vec<GroupShare>,
}

/// A row of `[[groups.share]]`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GroupShare {
    /// The members on the map instance.
    pub members: u8,
    /// The level experience share, over `denominator`.
    pub level: u16,
    /// The job experience share, over `denominator`.
    pub job: u16,
}

/// `[experience]` as written.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ExperienceDoc {
    /// The highest level.
    pub max_level: u8,
    /// The highest job level of every class but the adventurer.
    pub max_job_level: u8,
    /// The highest job level of an adventurer.
    pub max_adventurer_job_level: u8,
    /// The highest hero level.
    pub max_hero_level: u8,
    /// Up to this level, HP and MP refill each time the experience bar passes a tenth.
    pub refill_tenths_up_to_level: u8,
    /// The experience a character of level `n` needs for level `n + 1`, from level 1.
    pub level: Vec<u64>,
    /// The job experience of job level `n`, from job level 1, every class but the adventurer.
    pub job: Vec<u64>,
    /// The job experience of an adventurer's job level `n`, from job level 1.
    pub adventurer_job: Vec<u64>,
    /// The experience of hero level `n`, from hero level 1.
    pub hero: Vec<u64>,
    /// The penalty by level difference.
    pub penalty: Penalty,
    /// A low-level character's experience multiplier, by its level (`up_to_level`, rising; above the last band, 1).
    #[serde(default)]
    pub low_level: Vec<LevelTimes>,
    /// A low-level character's job experience multiplier, by its level, as `low_level`.
    #[serde(default)]
    pub low_job: Vec<LevelTimes>,
}

/// `[experience.penalty]`: experience in percent by how many levels the player is above the monster.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Penalty {
    /// Up to this many levels above: no penalty.
    pub free: u8,
    /// The percent at `free + 1`, `free + 2`, ... levels above.
    pub steps: Vec<u8>,
    /// The percent beyond the steps.
    pub beyond: u8,
    /// From this monster level on, job experience has no penalty.
    pub job_free_from_monster_level: u8,
    /// A killer that is not the monster's owner (its first damager) gets the experience divided by this.
    pub not_owner_divisor: u8,
}

/// `[gold]`: a kill's gold, `rand(min × level, max × level)` of the monster's level.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct GoldDoc {
    /// The item gold lies on the ground as (the client's gold item).
    #[serde(default = "gold_item")]
    pub item: u32,
    /// The least gold per monster level.
    pub min_per_level: u32,
    /// The most gold per monster level.
    pub max_per_level: u32,
    /// The chance of gold, in percent.
    pub chance_percent: u8,
    /// Gold drops on base maps only.
    pub base_maps_only: bool,
    /// The races (the client's race codes) that drop no gold.
    #[serde(default)]
    pub no_gold_races: Vec<u8>,
}

/// `[drops]`: the drop penalty of a player far above a monster.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct DropRulesDoc {
    /// More than this many levels above the monster ...
    pub penalty_level_gap: u8,
    /// ... of a monster below this level ...
    pub penalty_below_monster_level: u8,
    /// ... the chance of each drop is this percent of itself, and no gold drops.
    pub penalty_percent: u8,
}

/// `[rates]`: multipliers of the official values (1: the official game).
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Rates {
    /// Experience.
    #[serde(default = "one")]
    pub xp: u16,
    /// Job experience.
    #[serde(default = "one")]
    pub job_xp: u16,
    /// Hero experience.
    #[serde(default = "one")]
    pub hero_xp: u16,
    /// The chance of each drop.
    #[serde(default = "one")]
    pub drop: u16,
    /// The amount of gold.
    #[serde(default = "one")]
    pub gold: u16,
}

/// The client's gold item (reference server: its item numbers, `GOLD`).
pub const GOLD_ITEM: u32 = 1046;

const fn gold_item() -> u32 {
    GOLD_ITEM
}

const fn one() -> u16 {
    1
}

impl Default for Rates {
    fn default() -> Self {
        Self {
            xp: 1,
            job_xp: 1,
            hero_xp: 1,
            drop: 1,
            gold: 1,
        }
    }
}

/// `[regeneration]` as written.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct RegenerationDoc {
    /// A standing player regenerates every this many milliseconds.
    pub interval_ms: u32,
    /// A sitting player, every this many.
    pub sitting_interval_ms: u32,
    /// No regeneration for this long after damage taken.
    pub after_damage_ms: u32,
    /// No regeneration for this long after a skill used.
    pub after_skill_ms: u32,
    /// The percent of a sitting player's regeneration a standing one gets, by level band.
    pub standing: Vec<LevelBand>,
    /// Each class's HP and MP per regeneration while sitting.
    pub class: Vec<ClassRegenDoc>,
}

/// A level band: up to `up_to_level`, `percent`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LevelBand {
    /// The highest level of the band (the last band reaches every level above).
    pub up_to_level: u8,
    /// Its percent.
    pub percent: u8,
}

/// A multiplier by level band: up to `up_to_level`, `times`.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct LevelTimes {
    /// The highest level of the band.
    pub up_to_level: u8,
    /// Its multiplier (at least 1).
    pub times: u8,
}

/// A class's regeneration as written.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct ClassRegenDoc {
    /// The class.
    pub class: Name<Class>,
    /// HP per regeneration.
    pub hp: u32,
    /// MP per regeneration.
    pub mp: u32,
}

/// `[revive]`: the revive choices of a dead player (owner question 1 of `docs/plan/phase-5.md`).
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Revive {
    /// The dialog is offered this long after death.
    pub dialog_delay_ms: u32,
    /// Without an answer, the player goes to the save point this long after death.
    pub forced_delay_ms: u32,
    /// Up to this level reviving in place is free, with full HP and MP.
    pub free_up_to_level: u8,
    /// Above it, reviving in place costs this item ...
    pub item: u32,
    /// ... this many of it ...
    pub item_amount: u32,
    /// ... and gives this percent of HP and MP.
    pub paid_percent: u8,
}

/// `[ground]`: items on the ground.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Ground {
    /// An item on the ground goes after this long.
    pub lifetime_ms: u32,
    /// For this long only its owner may pick it up.
    pub owner_ms: u32,
    /// At most this many on a map instance (the oldest goes).
    pub per_instance: u16,
}

/// `[ai]`: the monsters' timings and distances.
#[derive(Clone, Copy, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct Ai {
    /// An idle monster thinks every this many milliseconds.
    pub idle_think_ms: u32,
    /// A chasing monster moves a step batch every this many.
    pub chase_think_ms: u32,
    /// A monster repositioning next to its target thinks every this many.
    pub reposition_ms: u32,
    /// An idle monster wanders within this many cells of its spawn.
    pub wander_radius: u8,
    /// A monster keeps a target this long after the target's last hit.
    pub attention_ms: u32,
    /// Chasing or returning, a monster moves at this percent of its speed.
    pub chase_speed_percent: u16,
    /// A step batch is this percent of the speed in cells, rounded up.
    pub step_batch_percent: u8,
    /// A returning monster gives up after this many blocked steps and stands there.
    pub return_blocked_steps: u8,
}

/// A class's regeneration, checked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[non_exhaustive]
pub struct ClassRegen {
    /// The class.
    pub class: Class,
    /// HP per regeneration.
    pub hp: u32,
    /// MP per regeneration.
    pub mp: u32,
}

/// The progression tables and constants, checked ([`crate::reload::ContentPart::Progression`]). Empty (every table
/// empty, every constant 0, the rates 1) when the content has no `progression.toml`: [`Progression::is_present`].
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Progression {
    present: bool,
    experience: ExperienceDoc,
    gold: GoldDoc,
    drops: DropRulesDoc,
    rates: Rates,
    regeneration: RegenerationDoc,
    classes: Box<[ClassRegen]>,
    revive: Revive,
    ground: Ground,
    ai: Ai,
    groups: GroupsDoc,
}

/// The longest a think may wait (`[ai]` `idle_think_ms`, `chase_think_ms`, `reposition_ms`): a minute.
pub const MAX_THINK_MS: u32 = 60_000;

/// The longest a monster's attention may last (`[ai]` `attention_ms`): ten minutes.
pub const MAX_ATTENTION_MS: u32 = 600_000;

/// The longest experience table.
pub const MAX_TABLE: usize = 255;

impl Progression {
    /// Whether the content has `progression.toml`.
    #[must_use]
    pub const fn is_present(&self) -> bool {
        self.present
    }

    /// `[experience]`: the tables and their penalty.
    #[must_use]
    pub const fn experience(&self) -> &ExperienceDoc {
        &self.experience
    }

    /// The experience a character of `level` needs for the next level; none at the highest level or past the table.
    #[must_use]
    pub fn level_xp(&self, level: u8) -> Option<u64> {
        need(&self.experience.level, level, self.experience.max_level)
    }

    /// The job experience a character of `job_level` needs for the next one (an adventurer's table when `adventurer`).
    #[must_use]
    pub fn job_xp(&self, job_level: u8, adventurer: bool) -> Option<u64> {
        if adventurer {
            need(
                &self.experience.adventurer_job,
                job_level,
                self.experience.max_adventurer_job_level,
            )
        } else {
            need(&self.experience.job, job_level, self.experience.max_job_level)
        }
    }

    /// The hero experience a character of `hero_level` needs for the next one.
    #[must_use]
    pub fn hero_xp(&self, hero_level: u8) -> Option<u64> {
        need(&self.experience.hero, hero_level, self.experience.max_hero_level)
    }

    /// The experience percent of a player `above` levels above the monster ([`Penalty`]; 100 at or below `free`).
    #[must_use]
    pub fn penalty_percent(&self, above: i32) -> u8 {
        let penalty = &self.experience.penalty;
        let Ok(past) = usize::try_from(above - i32::from(penalty.free)) else {
            return 100;
        };
        match past.checked_sub(1) {
            None => 100,
            Some(step) => penalty.steps.get(step).copied().unwrap_or(penalty.beyond),
        }
    }

    /// The experience multiplier of a character of `level` (`[experience]` `low_level`; 1 above its bands).
    #[must_use]
    pub fn low_level_times(&self, level: u8) -> u8 {
        band_times(&self.experience.low_level, level)
    }

    /// The job experience multiplier of a character of `level` (`[experience]` `low_job`; 1 above its bands).
    #[must_use]
    pub fn low_job_times(&self, level: u8) -> u8 {
        band_times(&self.experience.low_job, level)
    }

    /// `[gold]`.
    #[must_use]
    pub const fn gold(&self) -> &GoldDoc {
        &self.gold
    }

    /// `[drops]`.
    #[must_use]
    pub const fn drops(&self) -> &DropRulesDoc {
        &self.drops
    }

    /// `[rates]`.
    #[must_use]
    pub const fn rates(&self) -> &Rates {
        &self.rates
    }

    /// `[regeneration]`: its timings and bands (its class list is [`Progression::class_regen`]).
    #[must_use]
    pub const fn regeneration(&self) -> &RegenerationDoc {
        &self.regeneration
    }

    /// A class's regeneration while sitting.
    #[must_use]
    pub fn class_regen(&self, class: Class) -> Option<&ClassRegen> {
        self.classes.iter().find(|regen| regen.class == class)
    }

    /// The percent of the sitting regeneration a standing player of `level` gets (the band holding it, else the
    /// last).
    #[must_use]
    pub fn standing_percent(&self, level: u8) -> u8 {
        let bands = &self.regeneration.standing;
        bands
            .iter()
            .find(|band| level <= band.up_to_level)
            .or_else(|| bands.last())
            .map_or(0, |band| band.percent)
    }

    /// `[revive]`.
    #[must_use]
    pub const fn revive(&self) -> &Revive {
        &self.revive
    }

    /// `[ground]`.
    #[must_use]
    pub const fn ground(&self) -> &Ground {
        &self.ground
    }

    /// `[ai]`.
    #[must_use]
    pub const fn ai(&self) -> &Ai {
        &self.ai
    }

    /// `[groups]`.
    #[must_use]
    pub const fn groups(&self) -> &GroupsDoc {
        &self.groups
    }

    /// The share row of `members` on the killer's map instance; none alone, or above the table.
    #[must_use]
    pub fn group_share(&self, members: u8) -> Option<GroupShare> {
        self.groups.share.iter().find(|row| row.members == members).copied()
    }

    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        let experience = &self.experience;
        (experience.level.capacity()
            + experience.job.capacity()
            + experience.adventurer_job.capacity()
            + experience.hero.capacity())
            * size_of::<u64>()
            + experience.penalty.steps.capacity()
            + (experience.low_level.capacity() + experience.low_job.capacity()) * size_of::<LevelTimes>()
            + self.gold.no_gold_races.capacity()
            + self.regeneration.standing.capacity() * size_of::<LevelBand>()
            + self.regeneration.class.capacity() * size_of::<ClassRegenDoc>()
            + size_of_val(&*self.classes)
            + self.groups.share.capacity() * size_of::<GroupShare>()
    }

    /// The document checked: each table 1 to [`MAX_TABLE`] values above 0 and long enough for its highest level, the
    /// percents within 0–100, the penalty steps falling, gold's least not above its most, every interval and rate
    /// above 0, the standing bands rising, each class's regeneration once and none missing.
    pub fn check(doc: &ProgressionDoc, location: &Location, problems: &mut Vec<Problem>) -> Option<Self> {
        let before = problems.len();
        let range = |problems: &mut Vec<Problem>, field: &'static str, value: i64, least: i64, most: i64| {
            if !(least..=most).contains(&value) {
                let reason = Reason::OutOfRange { value, least, most };
                problems.push(Problem::new(location.field(field), reason));
            }
        };
        let experience = &doc.experience;
        for (field, table, max) in [
            ("experience.level", &experience.level, experience.max_level),
            ("experience.job", &experience.job, experience.max_job_level),
            (
                "experience.adventurer_job",
                &experience.adventurer_job,
                experience.max_adventurer_job_level,
            ),
            ("experience.hero", &experience.hero, experience.max_hero_level),
        ] {
            let length = i64::try_from(table.len()).unwrap_or(i64::MAX);
            range(problems, field, length, 1, MAX_TABLE as i64);
            // A level below the highest needs its value: the table holds at least `max - 1` of them.
            range(
                problems,
                field,
                length,
                i64::from(max.saturating_sub(1)),
                MAX_TABLE as i64,
            );
            if table.contains(&0) {
                range(problems, field, 0, 1, i64::MAX);
            }
        }
        for (field, max) in [
            ("experience.max_level", experience.max_level),
            ("experience.max_job_level", experience.max_job_level),
            (
                "experience.max_adventurer_job_level",
                experience.max_adventurer_job_level,
            ),
            ("experience.max_hero_level", experience.max_hero_level),
        ] {
            range(problems, field, i64::from(max), 1, i64::from(u8::MAX));
        }
        let penalty = &experience.penalty;
        let mut last = 100;
        for &step in &penalty.steps {
            range(problems, "experience.penalty.steps", i64::from(step), 0, last);
            last = i64::from(step);
        }
        range(
            problems,
            "experience.penalty.beyond",
            i64::from(penalty.beyond),
            0,
            last,
        );
        range(
            problems,
            "experience.penalty.not_owner_divisor",
            i64::from(penalty.not_owner_divisor),
            1,
            i64::from(u8::MAX),
        );
        let gold = &doc.gold;
        range(
            problems,
            "gold.min_per_level",
            i64::from(gold.min_per_level),
            0,
            i64::from(gold.max_per_level),
        );
        range(problems, "gold.chance_percent", i64::from(gold.chance_percent), 0, 100);
        range(
            problems,
            "drops.penalty_percent",
            i64::from(doc.drops.penalty_percent),
            0,
            100,
        );
        let rates = &doc.rates;
        for (field, rate) in [
            ("rates.xp", rates.xp),
            ("rates.job_xp", rates.job_xp),
            ("rates.hero_xp", rates.hero_xp),
            ("rates.drop", rates.drop),
            ("rates.gold", rates.gold),
        ] {
            range(problems, field, i64::from(rate), 1, i64::from(u16::MAX));
        }
        let regeneration = &doc.regeneration;
        let ai = &doc.ai;
        for (field, value) in [
            ("regeneration.interval_ms", regeneration.interval_ms),
            ("regeneration.sitting_interval_ms", regeneration.sitting_interval_ms),
            ("ground.lifetime_ms", doc.ground.lifetime_ms),
            ("ground.per_instance", u32::from(doc.ground.per_instance)),
        ] {
            if value == 0 {
                problems.push(Problem::new(location.field(field), Reason::Zero));
            }
        }
        // The AI's timings and percents: above 0 (`Zero`), and within what its arithmetic supports (`format.md` §5).
        for (field, value, most) in [
            ("ai.idle_think_ms", ai.idle_think_ms, MAX_THINK_MS),
            ("ai.chase_think_ms", ai.chase_think_ms, MAX_THINK_MS),
            ("ai.reposition_ms", ai.reposition_ms, MAX_THINK_MS),
            ("ai.attention_ms", ai.attention_ms, MAX_ATTENTION_MS),
            ("ai.chase_speed_percent", u32::from(ai.chase_speed_percent), 1_000),
            ("ai.step_batch_percent", u32::from(ai.step_batch_percent), 100),
        ] {
            if value == 0 {
                problems.push(Problem::new(location.field(field), Reason::Zero));
            } else {
                range(problems, field, i64::from(value), 1, i64::from(most));
            }
        }
        range(
            problems,
            "ground.owner_ms",
            i64::from(doc.ground.owner_ms),
            0,
            i64::from(doc.ground.lifetime_ms),
        );
        range(
            problems,
            "revive.paid_percent",
            i64::from(doc.revive.paid_percent),
            1,
            100,
        );
        for (field, bands) in [
            ("experience.low_level", &experience.low_level),
            ("experience.low_job", &experience.low_job),
        ] {
            rising(problems, location, field, bands);
        }
        if regeneration.standing.is_empty() {
            problems.push(Problem::new(location.field("regeneration.standing"), Reason::Missing));
        }
        let mut below = None;
        for band in &regeneration.standing {
            range(problems, "regeneration.standing", i64::from(band.percent), 0, 100);
            if below.is_some_and(|below| band.up_to_level <= below) {
                let reason = Reason::OutOfRange {
                    value: i64::from(band.up_to_level),
                    least: below.map_or(0, |below: u8| i64::from(below) + 1),
                    most: i64::from(u8::MAX),
                };
                problems.push(Problem::new(location.field("regeneration.standing"), reason));
            }
            below = Some(band.up_to_level);
        }
        let mut classes: Vec<ClassRegen> = Vec::with_capacity(regeneration.class.len());
        for entry in &regeneration.class {
            let Name(class) = entry.class;
            if classes.iter().any(|known| known.class == class) {
                let reason = Reason::Duplicate {
                    kind: ContentKind::Progression,
                    id: u32::from(class.code()),
                };
                problems.push(Problem::new(location.field("regeneration.class"), reason));
                continue;
            }
            classes.push(ClassRegen {
                class,
                hp: entry.hp,
                mp: entry.mp,
            });
        }
        for &class in <Class as Named>::ALL {
            if !classes.iter().any(|known| known.class == class) {
                let reason = Reason::MissingClass(class);
                problems.push(Problem::new(location.field("regeneration.class"), reason));
            }
        }
        groups(&doc.groups, location, problems);
        classes.sort_by_key(|regen| regen.class);
        (problems.len() == before).then(|| Self {
            present: true,
            experience: doc.experience.clone(),
            gold: doc.gold.clone(),
            drops: doc.drops,
            rates: doc.rates,
            regeneration: doc.regeneration.clone(),
            classes: classes.into(),
            revive: doc.revive,
            ground: doc.ground,
            ai: doc.ai,
            groups: doc.groups.clone(),
        })
    }
}

/// `[groups]`: the denominator and the divisor above 0; at least one row, the member counts rising from 2; each share
/// above 0 and at most the denominator.
fn groups(groups: &GroupsDoc, location: &Location, problems: &mut Vec<Problem>) {
    for (field, value) in [
        ("groups.denominator", groups.denominator),
        ("groups.outside_owner_divisor", u16::from(groups.outside_owner_divisor)),
    ] {
        if value == 0 {
            problems.push(Problem::new(location.field(field), Reason::Zero));
        }
    }
    let at = location.field("groups.share");
    if groups.share.is_empty() {
        problems.push(Problem::new(at.clone(), Reason::Missing));
    }
    let mut below = 1;
    for row in &groups.share {
        if row.members <= below {
            let reason = Reason::OutOfRange {
                value: i64::from(row.members),
                least: i64::from(below) + 1,
                most: i64::from(u8::MAX),
            };
            problems.push(Problem::new(at.clone(), reason));
        }
        below = row.members;
        for share in [row.level, row.job] {
            if !(1..=groups.denominator).contains(&share) {
                let reason = Reason::OutOfRange {
                    value: i64::from(share),
                    least: 1,
                    most: i64::from(groups.denominator),
                };
                problems.push(Problem::new(at.clone(), reason));
            }
        }
    }
}

/// The multiplier of the band holding `level`, 1 above the last.
fn band_times(bands: &[LevelTimes], level: u8) -> u8 {
    bands
        .iter()
        .find(|band| level <= band.up_to_level)
        .map_or(1, |band| band.times)
}

/// Bands whose levels do not rise, or with a multiplier of 0, are refused (`OutOfRange`).
fn rising(problems: &mut Vec<Problem>, location: &Location, field: &'static str, bands: &[LevelTimes]) {
    let mut below: Option<u8> = None;
    for band in bands {
        if band.times == 0 {
            let reason = Reason::OutOfRange {
                value: 0,
                least: 1,
                most: i64::from(u8::MAX),
            };
            problems.push(Problem::new(location.field(field), reason));
        }
        if let Some(below) = below
            && band.up_to_level <= below
        {
            let reason = Reason::OutOfRange {
                value: i64::from(band.up_to_level),
                least: i64::from(below) + 1,
                most: i64::from(u8::MAX),
            };
            problems.push(Problem::new(location.field(field), reason));
        }
        below = Some(band.up_to_level);
    }
}

/// The value of `level` (from 1) of a table, below the highest level.
fn need(table: &[u64], level: u8, max: u8) -> Option<u64> {
    if level == 0 || level >= max {
        return None;
    }
    table.get(usize::from(level) - 1).copied()
}
