//! The content format: `content.toml` at the root of a content folder says which format its files are written in
//! (`docs/spec/content/format.md` §1).

use serde::{Deserialize, Serialize};

/// The format this server reads: 3 since Phase 5's server data (`spawns/`, `drops/`, `progression.toml`; decision D80
/// of `docs/plan/phase-5.md`); 2 brought Phase 4's game data (`items/`, `cards/`, `skills/`, `monsters/`, `upgrades/`,
/// `texts/`, `classes.toml`, `bcards.toml`; decision D73).
pub const FORMAT: u32 = 3;

/// `content.toml` as written: `format = 3`.
#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(deny_unknown_fields)]
pub struct FormatDoc {
    /// The format number.
    pub format: u32,
}

impl FormatDoc {
    /// The document of the format this server reads.
    #[must_use]
    pub const fn current() -> Self {
        Self { format: FORMAT }
    }
}
