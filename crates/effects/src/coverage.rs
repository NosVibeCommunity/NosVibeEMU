//! The coverage report: how often each server id (and shell and cellon option) is used by the content, and what
//! the table makes of it (plan §8.1). `content.status` and `importer check` print it.

use crate::decode::{Meaning, row};
use crate::model::{Inert, Verification};
use crate::options::{CellonOption, ShellOption};
use crate::raw::ServerId;

/// What the decode table makes of a server id, for the report.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CoverageClass {
    /// Decoded into a stat, bucket, proc, state or special a planned system reads.
    Decoded,
    /// Decoded into a stat no planned system reads yet (D61).
    Dormant,
    /// Decoded as inert on purpose: markers, client-only visuals, empty sub-types.
    Inert,
    /// No source says what it does: inert and marked unknown.
    Unknown,
}

impl CoverageClass {
    /// Every class, in report order.
    pub const ALL: [Self; 4] = [Self::Decoded, Self::Dormant, Self::Inert, Self::Unknown];

    /// The class of a server id.
    #[must_use]
    pub fn of(id: ServerId) -> Self {
        let row = row(id);
        match (row.meaning, row.status) {
            (Meaning::Inert(Inert::Unknown), _) | (_, Verification::Unknown) => Self::Unknown,
            (Meaning::Inert(_), _) => Self::Inert,
            (Meaning::Stat(stat, _), _) if stat.dormant() => Self::Dormant,
            _ => Self::Decoded,
        }
    }

    /// The stable name.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Decoded => "decoded",
            Self::Dormant => "dormant",
            Self::Inert => "inert",
            Self::Unknown => "unknown",
        }
    }
}

/// Use counts per server id and option. Fixed order, so two reports of the same content are equal.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Coverage {
    bcards: Box<[u32]>,
    shells: [u32; ShellOption::COUNT],
    cellons: [u32; CellonOption::COUNT],
}

/// One used server id in the report.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CoverageEntry {
    /// The server id.
    pub id: ServerId,
    /// How many slots use it.
    pub uses: u32,
    /// What the table makes of it.
    pub class: CoverageClass,
    /// How sure the row is.
    pub status: Verification,
}

/// Totals per class: how many distinct ids and how many uses.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct CoverageTotals {
    /// Distinct server ids used.
    pub ids: u32,
    /// Slots using them.
    pub uses: u32,
}

impl Default for Coverage {
    fn default() -> Self {
        Self::new()
    }
}

impl Coverage {
    /// An empty report.
    #[must_use]
    pub fn new() -> Self {
        Self {
            bcards: vec![0; ServerId::COUNT].into_boxed_slice(),
            shells: [0; ShellOption::COUNT],
            cellons: [0; CellonOption::COUNT],
        }
    }

    /// Counts one slot using a server id.
    pub fn count(&mut self, id: ServerId) {
        if let Some(uses) = self.bcards.get_mut(id.index()) {
            *uses = uses.saturating_add(1);
        }
    }

    /// Counts one shell line.
    pub fn count_shell(&mut self, option: ShellOption) {
        self.shells[option.index()] = self.shells[option.index()].saturating_add(1);
    }

    /// Counts one cellon line.
    pub fn count_cellon(&mut self, option: CellonOption) {
        self.cellons[option.index()] = self.cellons[option.index()].saturating_add(1);
    }

    /// Adds another report's counts (one report per content file, merged).
    pub fn merge(&mut self, other: &Self) {
        for (mine, theirs) in self.bcards.iter_mut().zip(other.bcards.iter()) {
            *mine = mine.saturating_add(*theirs);
        }
        for (mine, theirs) in self.shells.iter_mut().zip(other.shells) {
            *mine = mine.saturating_add(theirs);
        }
        for (mine, theirs) in self.cellons.iter_mut().zip(other.cellons) {
            *mine = mine.saturating_add(theirs);
        }
    }

    /// How many slots use a server id.
    #[must_use]
    pub fn uses(&self, id: ServerId) -> u32 {
        self.bcards.get(id.index()).copied().unwrap_or(0)
    }

    /// How many lines use a shell option.
    #[must_use]
    pub fn shell_uses(&self, option: ShellOption) -> u32 {
        self.shells[option.index()]
    }

    /// How many lines use a cellon option.
    #[must_use]
    pub fn cellon_uses(&self, option: CellonOption) -> u32 {
        self.cellons[option.index()]
    }

    /// Every used server id, in table order.
    pub fn entries(&self) -> impl Iterator<Item = CoverageEntry> + '_ {
        ServerId::all().filter_map(|id| {
            let uses = self.uses(id);
            (uses > 0).then(|| CoverageEntry {
                id,
                uses,
                class: CoverageClass::of(id),
                status: row(id).status,
            })
        })
    }

    /// The totals of one class.
    #[must_use]
    pub fn totals(&self, class: CoverageClass) -> CoverageTotals {
        self.entries()
            .filter(|entry| entry.class == class)
            .fold(CoverageTotals::default(), |totals, entry| CoverageTotals {
                ids: totals.ids + 1,
                uses: totals.uses.saturating_add(entry.uses),
            })
    }
}
