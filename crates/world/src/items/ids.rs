//! [`ItemIds`]: the item numbers a shard may give new items, handed out by the database in blocks (D66).

use ids::{ItemInstanceId, ItemVnum};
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

/// The items no new instance may be made of while a production commit that removes them is being committed
/// (`docs/spec/content/reload.md` §2, "Removed items"; PR #12 P3, Q1), with the generation of the reload that set it.
///
/// Each reload that blocks takes a higher generation than any before it. A block or lift of a generation older than
/// the latest one seen is ignored, so a message of an earlier reload that arrives late never sets a block nobody lifts,
/// nor lifts a later reload's block.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemBlock {
    generation: u64,
    vnums: Box<[ItemVnum]>,
}

impl ItemBlock {
    /// A block as a recording's snapshot holds it.
    #[must_use]
    pub fn restore(generation: u64, vnums: Box<[ItemVnum]>) -> Self {
        Self { generation, vnums }
    }

    /// The latest generation seen (a block's or a lift's); 0 before any.
    #[must_use]
    pub const fn generation(&self) -> u64 {
        self.generation
    }

    /// The items blocked now; empty when none.
    #[must_use]
    pub fn vnums(&self) -> &[ItemVnum] {
        &self.vnums
    }

    /// Whether `vnum` is blocked now.
    #[must_use]
    pub fn blocks(&self, vnum: ItemVnum) -> bool {
        self.vnums.contains(&vnum)
    }

    /// Reload `generation` blocks `vnums`, unless a reload as late or later was seen: whether it took.
    pub fn block(&mut self, generation: u64, vnums: Box<[ItemVnum]>) -> bool {
        if generation <= self.generation {
            return false;
        }
        self.generation = generation;
        self.vnums = vnums;
        true
    }

    /// Reload `generation` lifts its block, unless a later reload was seen (whose block stays): whether it took. A
    /// lift that comes before its own block (none does now) leaves that block ignored when it comes.
    pub fn lift(&mut self, generation: u64) -> bool {
        if generation < self.generation {
            return false;
        }
        self.generation = generation;
        self.vnums = Box::default();
        true
    }

    /// A commit lifts any block (the removed items are not in its version); the generation stays, so an older block
    /// still on its way is ignored.
    pub fn clear(&mut self) {
        self.vnums = Box::default();
    }
}

#[cfg(test)]
mod block_tests {
    use super::ItemBlock;
    use ids::ItemVnum;

    fn vnums(raw: &[u32]) -> Box<[ItemVnum]> {
        raw.iter().copied().map(ItemVnum::new).collect()
    }

    /// PR #12 Q1: a late message of an earlier reload is ignored; a lift clears its own reload's block only.
    #[test]
    fn only_the_latest_reload_sets_or_lifts_the_block() {
        let mut block = ItemBlock::default();
        assert!(block.block(1, vnums(&[7])));
        assert!(block.blocks(ItemVnum::new(7)));
        // Reload 1 lifted, then reload 2 blocked: reload 1's block arriving late is ignored.
        assert!(block.lift(1));
        assert!(block.block(2, vnums(&[8])));
        assert!(!block.block(1, vnums(&[7])));
        assert!(!block.lift(1), "an older lift leaves reload 2's block");
        assert_eq!(block.vnums(), &vnums(&[8])[..]);
        assert!(block.lift(2));
        assert!(block.vnums().is_empty());
        // A lift before its block (reload 3 abandoned): the block arriving after it is ignored.
        assert!(block.lift(3));
        assert!(!block.block(3, vnums(&[9])));
        assert!(block.vnums().is_empty());
        // A commit clears; an older block after it is still ignored.
        assert!(block.block(4, vnums(&[9])));
        block.clear();
        assert!(!block.block(4, vnums(&[9])));
        assert_eq!((block.generation(), block.vnums().len()), (4, 0));
    }
}
