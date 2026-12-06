//! Pure item rules shared by the systems that change items: the draw of a shell's lines and the shell upgrade's line
//! rules ([`shells`]), the carving of runes ([`runes`]).
//!
//! Every draw takes its numbers from a `below` closure (`below(n)` is a number in `0..n`): the shard's generator in
//! game, a forced value in a scenario, a fixed sequence in a test. Nothing here keeps state.

pub mod runes;
pub mod shells;
