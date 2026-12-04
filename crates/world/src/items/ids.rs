//! [`ItemIds`]: the item numbers a shard may give new items, handed out by the database in blocks (D66).

use ids::ItemInstanceId;
use std::collections::VecDeque;

/// How many item numbers the host reserves for a shard at once.
pub const ITEM_ID_BLOCK: u32 = 1024;

/// A run of consecutive item numbers: `first`, `first + 1`, ... (`count` of them).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct IdRun {
    /// The first number.
    pub first: u64,
    /// How many.
    pub count: u32,
}

/// The item numbers a shard holds: the runs the host granted, used from the front.
///
/// The host grants a block of [`ITEM_ID_BLOCK`] at the shard's start; when fewer than half a block are left the shard
/// asks for another ([`ItemIds::wants_block`]), so it always has numbers the database will accept. A block may come as
/// several runs: the database's sequence is shared, and two reservations at once may interleave.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemIds {
    runs: VecDeque<IdRun>,
    /// Whether a block is asked for and not granted yet.
    requested: bool,
}

impl Default for ItemIds {
    fn default() -> Self {
        Self::new()
    }
}

impl ItemIds {
    /// No numbers yet, the first block asked for: the host grants it at the start.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            runs: VecDeque::new(),
            requested: true,
        }
    }

    /// The numbers as a recording stores them: the runs left and whether a block is asked for.
    #[must_use]
    pub fn restore(runs: Vec<IdRun>, requested: bool) -> Self {
        Self {
            runs: runs.into_iter().filter(|run| run.count > 0).collect(),
            requested,
        }
    }

    /// The runs left, in the order they are used.
    pub fn runs(&self) -> impl ExactSizeIterator<Item = &IdRun> {
        self.runs.iter()
    }

    /// Whether a block is asked for and not granted yet.
    #[must_use]
    pub const fn is_requested(&self) -> bool {
        self.requested
    }

    /// How many numbers are left.
    #[must_use]
    pub fn available(&self) -> u64 {
        self.runs.iter().map(|run| u64::from(run.count)).sum()
    }

    /// The next number, if any is left.
    pub fn take(&mut self) -> Option<ItemInstanceId> {
        let run = self.runs.front_mut()?;
        let id = run.first;
        run.first += 1;
        run.count -= 1;
        if run.count == 0 {
            self.runs.pop_front();
        }
        Some(ItemInstanceId::new(id))
    }

    /// Adds a granted block's runs; the request is answered.
    pub fn grant(&mut self, runs: &[IdRun]) {
        self.runs.extend(runs.iter().copied().filter(|run| run.count > 0));
        self.requested = false;
    }

    /// Whether the shard should ask for another block: fewer than half a block left and none asked for.
    #[must_use]
    pub fn wants_block(&self) -> bool {
        !self.requested && self.available() < u64::from(ITEM_ID_BLOCK / 2)
    }

    /// A block was asked for.
    pub fn requested(&mut self) {
        self.requested = true;
    }
}

/// Why a new item gets no number ([`crate::World::new_item_id`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum NoItemId {
    /// The shard has none left (before the host's first block arrives, or when items are made faster than blocks
    /// come).
    Exhausted,
    /// Its definition is being removed: a content change that removes it is being committed and no instance of it is
    /// made until the commit or its refusal reaches the shard (`docs/spec/content/reload.md` §2, "Removed items").
    Removing,
}
