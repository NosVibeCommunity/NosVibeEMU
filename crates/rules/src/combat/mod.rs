//! The damage pipeline (plan §8.3, phase 5 "The damage pipeline", D91–D94; `docs/spec/combat/damage.md`).
//!
//! - [`HitContext`]: what a hit reads, borrowed: the two sides ([`Fighter`], their modifiers as [`Layer`]s), the
//!   skill ([`SkillUse`]), the distance. The combat system builds it from the world; the rules never touch the world.
//! - [`HitOutcome`]: what the hit did: how it landed, the damage, the named intermediates ([`Values`]) and the
//!   actions it causes ([`Actions`]).
//! - [`Rolls`]: every random choice, named: [`SeededRolls`] in the game, [`Forced`] and [`Enumerate`] in tests and
//!   the lab.
//! - [`Trace`]: every stage, modifier and roll of a hit: [`Off`] costs nothing, [`Recorded`] keeps them.
//!
//! Deterministic: no I/O, no clock; randomness only through [`Rolls`].

mod conditions;
mod constants;
mod context;
mod modifiers;
mod outcome;
mod pipeline;
mod procs;
mod rolls;
pub mod stages;
mod trace;

pub use conditions::{holds, is_small, scale};
pub use constants::{Constants, matrix_index};
pub use context::{
    Attack, Defence, Direction, Fighter, FighterKind, HitContext, Layer, Mode, Plain, Race, Range, SkillUse,
    element_index, kind_index,
};
pub use outcome::{Actions, Fired, HitOutcome, Landing, MAX_ACTIONS, Side, SourceRef, Values};
pub use pipeline::hit;
pub use rolls::{Chance, Enumerate, Forced, Pick, Rolls, SeededRolls};
pub use trace::{
    Event, Input, ModifierRecord, Off, Recorded, RecordedStage, RollKind, RollRecord, Rounding, StageRecord, Step,
    Trace, Via,
};
