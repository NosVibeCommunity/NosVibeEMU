//! The kinds of game content and the pieces they are built from: each kind's document schema (what is written) and
//! definition (what code reads), the tables that hold them, grids, problems and the reload parts. The crate
//! `content` loads, checks, versions and serves them, and re-exports everything here: code outside the two crates
//! names these items through `content`.
