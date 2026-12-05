//! [`SpatialIndex`]: who stands near a cell of a map instance (D84, `docs/spec/monsters/entities.md` §3).
//!
//! The cells are grouped in buckets of [`BUCKET`] × [`BUCKET`]; the index is one list of (bucket, entity) pairs kept
//! sorted, so a bucket's entities sit together and a query reads, for each bucket row it covers, one run of the list
//! found by binary search. An instance with nothing on it holds nothing; one with `n` entities holds `n` pairs of 16
//! bytes, whatever the size of its map. A move within a bucket changes nothing; a move across buckets takes one entry
//! out and puts one in (a shift of the list: a few hundred entries at most, cheaper than a table of buckets for the
//! maps the game has). Warm, nothing allocates.
//!
//! Visibility does not use it (D19: every entity of an instance is sent to all its players); AI notice, area skills,
//! kills and pickups around a cell do.

use crate::entity::{EntityKinds, Local};
use content::CellPos;

/// The side of a bucket, in cells.
///
/// Source: plan (`docs/plan/phase-5.md`, D84): a notice range or an area skill (a few cells) reads a handful of
/// buckets.
pub const BUCKET: u16 = 8;

/// The bucket of a cell: its row in the high half, its column in the low half, so buckets sort row by row.
const fn bucket(cell: CellPos) -> u32 {
    ((cell.y / BUCKET) as u32) << 16 | (cell.x / BUCKET) as u32
}

/// The entities of one map instance by bucket.
#[derive(Debug, Default)]
pub(crate) struct SpatialIndex {
    entries: Vec<(u32, Local)>,
}

impl SpatialIndex {
    /// Adds `entity` standing on `cell`.
    pub(crate) fn insert(&mut self, entity: Local, cell: CellPos) {
        let entry = (bucket(cell), entity);
        let at = self.entries.binary_search(&entry).unwrap_or_else(|at| at);
        self.entries.insert(at, entry);
    }

    /// Takes `entity` standing on `cell` out; whether it was there.
    pub(crate) fn remove(&mut self, entity: Local, cell: CellPos) -> bool {
        match self.entries.binary_search(&(bucket(cell), entity)) {
            Ok(at) => {
                self.entries.remove(at);
                true
            }
            Err(_) => false,
        }
    }

    /// `entity` moved from `from` to `to`.
    pub(crate) fn moved(&mut self, entity: Local, from: CellPos, to: CellPos) {
        if bucket(from) != bucket(to) {
            self.remove(entity, from);
            self.insert(entity, to);
        }
    }

    /// Calls `found` for every entity of a kind of `kinds` in the buckets that cover the square of `radius` cells
    /// around `cell`, bucket row by bucket row, each bucket in entity order (a fixed order). It may name entities
    /// outside the square: the caller checks the cell.
    pub(crate) fn candidates(&self, cell: CellPos, radius: u16, kinds: EntityKinds, mut found: impl FnMut(Local)) {
        let low = |v: u16| v.saturating_sub(radius) / BUCKET;
        let high = |v: u16| v.saturating_add(radius) / BUCKET;
        let (left, right) = (u32::from(low(cell.x)), u32::from(high(cell.x)));
        for row in u32::from(low(cell.y))..=u32::from(high(cell.y)) {
            let first = row << 16 | left;
            let last = row << 16 | right;
            let start = self.entries.partition_point(|&(b, _)| b < first);
            for &(b, entity) in self.entries.get(start..).unwrap_or_default() {
                if b > last {
                    break;
                }
                if kinds.contains(entity.kind()) {
                    found(entity);
                }
            }
        }
    }

    /// How many entities it holds.
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    /// The bytes it holds on the heap.
    pub(crate) fn heap_bytes(&self) -> usize {
        self.entries.capacity() * size_of::<(u32, Local)>()
    }
}
