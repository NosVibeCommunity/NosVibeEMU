//! Pure game formulas: positions and the walk check, the stat sheet, the damage pipeline; later procs and specials.
//!
//! Deterministic: no I/O, no wall clock, no global randomness. Time and randomness come from the caller.

pub mod combat;
pub mod position;
pub mod stats;
