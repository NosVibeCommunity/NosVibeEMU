//! Damage lab: the damage pipeline (`rules::combat`) against recorded evidence (phase 5 D92–D94;
//! `docs/spec/combat/damage.md` §8).
//!
//! - [`case`]: the observation format of `evidence/combat/<topic>/*.toml` and the hit it describes.
//! - [`check`]: every observation replayed with its damage rolls enumerated, for the formula in use and candidates.
//! - [`explain`]: one hit's stages, modifiers and rolls (`explain`), or its numbers as JSON (`eval`).
//! - [`coverage`]: the decode rows the observations touch and those combat reads that none touches.
//! - [`calc`]: the community calculator, asked slowly and cached outside the repositories.

pub mod calc;
pub mod case;
pub mod check;
pub mod coverage;
pub mod explain;
