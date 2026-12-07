//! The stat sheet (`docs/spec/stats/sheet.md`; plan phase 4, "Character stats", D62–D64).
//!
//! A [`StatSheet`] is everything a character's stats are made of: the class and level base ([`base`]), every worn
//! item (its definition's numbers and effects, its rarity bonus, its upgrade, its shell, rune and cellon lines, a
//! fairy's element) and the two tattoos. Each source adds [`Contribution`]s, kept with what gave them; always-on
//! values fold into totals per [`effects::StatId`] and per damage [`effects::Bucket`], conditional ones ("against
//! animals") and ones that never add stay apart, procs, states and specials are listed for Phase 5.
//!
//! - [`StatSheet::rebuild`] fills the sheet from a [`Holder`], its [`Gear`] and the content ([`StatsContent`]), in a
//!   fixed order, into the sheet's own buffers: once warm it allocates nothing. It runs when a source changes, never
//!   per hit.
//! - [`window`]: the values the client's character window shows (`sc`, the HP and MP maxima of `stat`, the speed of
//!   `cond`), from the same intermediates the damage pipeline reads.
//! - [`explain`]: a contribution in the client's own words (its BCard template, or its shell or cellon option text),
//!   for the stats API and `$stats` only.
//!
//! - a companion's sheet ([`StatSheet::rebuild_companion`], [`CompanionHolder`]): its monster's numbers at its level
//!   as the companion formulas give them (task 6.5), a partner's gear and card, its buffs.
//! - [`MonsterSheet`]: a monster kind's numbers, shared by every monster of the kind (phase 5, D88).
//!
//! Deterministic: no I/O, no clock, no randomness.

mod base;
mod caps;
mod explain;
mod input;
mod monster;
mod sheet;
mod sources;
mod upgrade;
mod window;

pub use base::{BaseStats, ClassKinds, HitKind, base, base_hp, base_mp, class_kinds};
pub use caps::{bucket_bounds, stat_bounds};
pub use explain::{Explained, StatsTexts, explain};
pub use input::{Bonus, BuffSlot, Gear, Holder, StatsContent, Transformed, WornItem, WornLines};
pub use monster::{
    FIXED_RACE, MonsterSheet, base_attack, base_defence, base_dodge, base_hit_rate, base_hp as monster_base_hp,
    base_mp as monster_base_mp,
};
pub use sheet::{
    ArmourNumbers, AttackProfile, Contribution, DefenceProfile, Entry, FairyProfile, ItemPart, ProcEntry, ProfileField,
    Source, SpecialEntry, PERFECTION_VALUES, SpecialistPart, SpecialistProfile, StatSheet, StateSet, Target, TextRef, Vitals,
    WeaponNumbers,
};
pub use sources::companion::{
    CompanionBase, CompanionHolder, CompanionMonster, Growth, base as companion_base, companion_kinds, curve_growth,
    fighting as companion_fighting, hp as companion_hp, mp as companion_mp,
};
pub use sources::specialist::{effective_levels, free_points};
pub use upgrade::{MAX_UPGRADE_LEAD, UPGRADE_BONUS_PCT, upgrade_bonus_pct};
pub use window::{Window, WindowAttack, window};
