//! The family's attack and defence upgrade (task 8.5, D163; `docs/spec/stats/sheet.md` §3.9): its percent added to the
//! holder's `dmg.total.family` (the type A kind of the attacker's side) and taken from its `dmg.total.received` (the
//! defender's side), for a family member and for its companions. Only the highest level bought counts (the client's
//! text: "When you acquire higher level skills, lower level ones will no longer be applied"); the families system
//! works out that percent from the upgrades and `families.toml`, and the gear gives it ([`Gear::family`]).
//!
//! Source: the client's upgrade texts (items 9679–9684: "attack and defence … for family members and their NosMates
//! … by 1 %" up to 10 %); reference servers, the damage extension (the attacker's damage multiplier plus the percent,
//! the defender's received multiplier minus it).

use crate::stats::input::Gear;
use crate::stats::sheet::{Source, StatSheet, Target};
use effects::Bucket;

/// Adds the family's percent of `gear`, if any.
pub(super) fn add(sheet: &mut StatSheet, gear: &dyn Gear) {
    add_percent(sheet, gear.family());
}

/// Adds a family percent (a companion's: its owner's family).
pub(super) fn add_percent(sheet: &mut StatSheet, percent: u8) {
    if percent == 0 {
        return;
    }
    let source = Source::Family { percent };
    let value = i32::from(percent);
    sheet.number(source, Target::Bucket(Bucket::TotalFamily), value);
    sheet.number(source, Target::Bucket(Bucket::TotalReceived), -value);
}
