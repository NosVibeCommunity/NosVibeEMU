//! What the economy tables share (format 5, `docs/plan/phase-7.md` D143, D150): materials (an item and an amount)
//! and rates in parts of 10,000, with their checks.

use crate::problem::{Location, Problem, Reason};
use ids::ItemVnum;
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// The unit of every rate of the economy tables: a rate is in parts of 10,000 (reference server; D143).
pub const RATE_UNIT: u16 = 10_000;

/// An item and how many of it an action spends: `{ item = 1014, amount = 20 }`.
#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(deny_unknown_fields)]
pub struct Material {
    /// The item.
    pub item: u32,
    /// How many, above 0.
    pub amount: u16,
}

impl Material {
    /// The item's ID.
    #[must_use]
    pub const fn vnum(&self) -> ItemVnum {
        ItemVnum::new(self.item)
    }
}

/// A list of materials: each amount above 0, each item once.
pub(crate) fn check_materials(materials: &[Material], at: &Location, problems: &mut Vec<Problem>) {
    let mut seen = BTreeSet::new();
    for material in materials {
        if material.amount == 0 {
            problems.push(Problem::new(at.clone(), Reason::Zero));
        }
        if !seen.insert(material.item) {
            problems.push(Problem::new(
                at.clone(),
                Reason::DuplicateName(format!("item {}", material.item)),
            ));
        }
    }
}

/// Rates that share one roll: their sum at most [`RATE_UNIT`] (success is the rest).
pub(crate) fn check_rates(rates: &[u16], at: &Location, problems: &mut Vec<Problem>) {
    let sum: u32 = rates.iter().map(|&rate| u32::from(rate)).sum();
    if sum > u32::from(RATE_UNIT) {
        problems.push(Problem::new(at.clone(), Reason::Rates { sum }));
    }
}

/// A value within `least..=most`.
pub(crate) fn check_range(value: i64, least: i64, most: i64, at: &Location, problems: &mut Vec<Problem>) {
    if !(least..=most).contains(&value) {
        problems.push(Problem::new(at.clone(), Reason::OutOfRange { value, least, most }));
    }
}

/// Keys that must rise strictly (levels, ranges of a table).
pub(crate) fn check_rising<T: Copy + Ord + Into<i64>>(
    keys: impl IntoIterator<Item = T>,
    at: &Location,
    problems: &mut Vec<Problem>,
) {
    let mut below: Option<T> = None;
    for key in keys {
        if let Some(below) = below
            && key <= below
        {
            problems.push(Problem::new(
                at.clone(),
                Reason::OutOfRange {
                    value: key.into(),
                    least: below.into() + 1,
                    most: i64::MAX,
                },
            ));
        }
        below = Some(key);
    }
}

/// Values that must never fall (costs by level).
pub(crate) fn check_never_falling<T: Copy + Ord + Into<i64>>(
    values: impl IntoIterator<Item = T>,
    at: &Location,
    problems: &mut Vec<Problem>,
) {
    let mut below: Option<T> = None;
    for value in values {
        if let Some(below) = below
            && value < below
        {
            problems.push(Problem::new(
                at.clone(),
                Reason::OutOfRange {
                    value: value.into(),
                    least: below.into(),
                    most: i64::MAX,
                },
            ));
        }
        below = Some(value);
    }
}

/// The bytes a list of materials holds on the heap.
pub(crate) fn materials_bytes(materials: &[Material]) -> usize {
    size_of_val(materials)
}

/// Whether a flag is off (for `skip_serializing_if`).
#[expect(
    clippy::trivially_copy_pass_by_ref,
    reason = "serde's skip_serializing_if passes a reference"
)]
pub(crate) const fn is_false(value: &bool) -> bool {
    !*value
}
