//! The content format: `content.toml` at the root of a content folder says which format its files are written in
//! (`docs/spec/content/format.md` §1).

use serde::{Deserialize, Serialize};

/// The format this server reads: 5 since Phase 7's economy (`dialogs.toml`, `shops/`, `recipes.toml`,
/// `upgrades/equipment.toml`, the cost tables of the upgrade files and `specialists.toml`, `world.toml` `[economy]`;
/// decision D150 of `docs/plan/phase-7.md`); 4 since Phase 6's specialist and companion tables (`specialists.toml`,
/// `companions.toml`, and new fields on items, skills and cards; decision D125 of `docs/plan/phase-6.md`); 3 brought
/// Phase 5's server data (`spawns/`, `drops/`, `progression.toml`; decision D80
/// of `docs/plan/phase-5.md`); 2 brought Phase 4's game data (`items/`, `cards/`, `skills/`, `monsters/`, `upgrades/`,
/// `texts/`, `classes.toml`, `bcards.toml`; decision D73).
pub const FORMAT: u32 = 5;

/// `content.toml` as written: `format = 5`.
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
