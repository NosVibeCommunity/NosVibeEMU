//! Pure game formulas: positions and the walk check, the stat sheet, the damage pipeline; what
//! fired effects ask for (`procs`).
//!
//! Deterministic: no I/O, no wall clock, no global randomness. Time and randomness come from the caller.

pub mod combat;
pub mod position;
pub mod procs;
pub mod specialist;
pub mod stats;
