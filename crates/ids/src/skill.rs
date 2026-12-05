//! Skill definitions.

use core::fmt;

/// The number ("vnum") of a skill definition (`Skill.dat`), as the client and the content know it. The client's
/// skills are numbered 1 to 2,018 (`docs/plan/phase-4.md`, Sources); tattoos are skills too.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SkillVnum(u16);

impl SkillVnum {
    /// The ID of its number.
    #[must_use]
    pub const fn new(number: u16) -> Self {
        Self(number)
    }

    /// The ID's number.
    #[must_use]
    pub const fn get(self) -> u16 {
        self.0
    }
}

impl From<u16> for SkillVnum {
    fn from(number: u16) -> Self {
        Self(number)
    }
}

impl From<SkillVnum> for u16 {
    fn from(id: SkillVnum) -> Self {
        id.0
    }
}

impl fmt::Display for SkillVnum {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        self.0.fmt(f)
    }
}
