//! Large tables (decision D58, `docs/spec/content/reload.md` §1): a kind of thousands of definitions is written in
//! files of 1,000 IDs, and each file is read into a [`Chunk`] of checked definitions, which the file's entry of the
//! source keeps. A [`ChunkedTable`] is the chunks in ID order: an unchanged file keeps its chunk, so a one-item reload
//! reads one file, and a table whose chunks are all its base's is its base's.

use crate::digest::Fnv1a;
use crate::table::{Definition, Same};
use core::fmt::Write as _;
use effects::Coverage;
use std::sync::Arc;

/// How many IDs a file of a large kind holds: `items/13.toml` holds 13,000–13,999.
pub const IDS_PER_FILE: u32 = 1000;

/// An ID of a large kind: its number decides its file.
pub trait NumberedId: Copy + Ord + core::fmt::Debug {
    /// The ID's number.
    fn number(self) -> u32;

    /// The file it belongs in: its thousands.
    fn thousand(self) -> u32 {
        self.number() / IDS_PER_FILE
    }
}

macro_rules! numbered {
    ($($id:ty),*) => {$(
        impl NumberedId for $id {
            fn number(self) -> u32 {
                u32::from(self.get())
            }
        }
    )*};
}

numbered!(ids::ItemVnum, ids::MonsterVnum, ids::CardId, ids::SkillVnum);

/// The definitions of one file of a large kind, checked alone, sorted by ID, every ID once and in the file's
/// thousands; with the line each was written on (for the problems of the whole-candidate checks) and its digest.
#[derive(Debug)]
pub struct Chunk<D> {
    /// The file.
    pub path: Arc<str>,
    /// Its thousands: every ID it holds is in `thousand × 1000 ..= thousand × 1000 + 999`.
    pub thousand: u32,
    rows: Box<[D]>,
    lines: Box<[u32]>,
    digest: u64,
    /// How often its slots use each server id.
    coverage: Coverage,
}

impl<D: Definition + core::fmt::Debug> Chunk<D>
where
    D::Id: NumberedId,
{
    /// The chunk of a file's definitions with their lines, sorted by ID here (the file checked every ID once).
    pub fn new(path: Arc<str>, thousand: u32, mut rows: Vec<(D, u32)>, coverage: Coverage) -> Self {
        rows.sort_by_key(|(row, _)| row.id());
        let mut digest = Fnv1a::new();
        let (rows, lines): (Vec<D>, Vec<u32>) = rows.into_iter().unzip();
        for row in &rows {
            let _ = write!(digest, "{row:?} ");
        }
        Self {
            path,
            thousand,
            rows: rows.into_boxed_slice(),
            lines: lines.into_boxed_slice(),
            digest: digest.finish(),
            coverage,
        }
    }
}

impl<D: Definition> Chunk<D> {
    /// Each definition with the line it starts on, in ID order.
    pub fn located(&self) -> impl Iterator<Item = (&D, usize)> {
        self.rows.iter().zip(
            self.lines
                .iter()
                .map(|&line| usize::try_from(line).unwrap_or(usize::MAX)),
        )
    }

    /// The definition with this ID.
    pub fn get(&self, id: D::Id) -> Option<&D>
    where
        D::Id: NumberedId,
    {
        let offset = (id.number() % IDS_PER_FILE) as usize;
        if let Some(row) = self.rows.get(offset)
            && row.id() == id
        {
            return Some(row);
        }
        self.rows
            .binary_search_by(|row| row.id().cmp(&id))
            .ok()
            .and_then(|index| self.rows.get(index))
    }

    /// How often its slots use each server id.
    pub const fn coverage(&self) -> &Coverage {
        &self.coverage
    }
}

/// What a definition holds on the heap beyond its own size: its boxed lists and texts (the memory budgets,
/// `docs/spec/toolkit/budgets.md`). Each large kind counts its own nested boxes.
pub trait HeapBytes {
    /// The bytes of its nested allocations.
    fn heap_bytes(&self) -> usize;
}

impl<D: Definition + HeapBytes> Chunk<D>
where
    D::Id: NumberedId,
{
    /// The heap bytes the chunk holds: its rows and line numbers, each row's nested allocations, its path and its
    /// coverage counts.
    pub fn heap_bytes(&self) -> usize {
        size_of_val(&*self.rows)
            + size_of_val(&*self.lines)
            + self.rows.iter().map(HeapBytes::heap_bytes).sum::<usize>()
            + self.path.len()
            + effects::ServerId::COUNT * size_of::<u32>()
    }
}

/// The heap bytes of the client's unknown rows: the list, each row's name and values.
pub fn unknown_bytes(unknown: &crate::kinds::item::Unknown) -> usize {
    size_of_val(&**unknown)
        + unknown
            .iter()
            .map(|(row, values)| row.len() + size_of_val(&**values))
            .sum::<usize>()
}

/// The definitions of a large kind: its chunks in ID order. A lookup is two binary searches (the chunk by thousands,
/// then the row); iteration is in ID order. Immutable and not `Clone`: a version holds it in an `Arc`.
#[derive(Debug)]
pub struct ChunkedTable<D> {
    chunks: Box<[Arc<Chunk<D>>]>,
    len: usize,
    digest: u64,
}

impl<D: Definition> ChunkedTable<D>
where
    D::Id: NumberedId,
{
    /// A table of chunks of distinct thousands, in any order.
    pub fn new(mut chunks: Vec<Arc<Chunk<D>>>) -> Self {
        chunks.sort_by_key(|chunk| chunk.thousand);
        debug_assert!(chunks.windows(2).all(|pair| pair[0].thousand < pair[1].thousand));
        let len = chunks.iter().map(|chunk| chunk.rows.len()).sum();
        let mut digest = Fnv1a::new();
        for chunk in &chunks {
            let _ = write!(digest, "{:016x} ", chunk.digest);
        }
        Self {
            chunks: chunks.into_boxed_slice(),
            len,
            digest: digest.finish(),
        }
    }

    /// The definition with this ID.
    #[must_use]
    pub fn get(&self, id: D::Id) -> Option<&D> {
        self.chunk(id.thousand()).and_then(|chunk| chunk.get(id))
    }

    /// Whether a definition has this ID.
    #[must_use]
    pub fn contains(&self, id: D::Id) -> bool {
        self.get(id).is_some()
    }

    /// Every definition, in ID order.
    pub fn iter(&self) -> impl DoubleEndedIterator<Item = &D> + Clone {
        self.chunks.iter().flat_map(|chunk| chunk.rows.iter())
    }

    /// How many definitions.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether there is none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Whether both hold the very same chunk of a thousands (the same allocation): an unchanged file keeps its chunk.
    #[must_use]
    pub fn shares_chunk(&self, other: &Self, thousand: u32) -> bool {
        matches!((self.chunk(thousand), other.chunk(thousand)), (Some(a), Some(b)) if Arc::ptr_eq(a, b))
    }

    /// The thousands of its chunks, in order.
    pub fn thousands(&self) -> impl Iterator<Item = u32> + '_ {
        self.chunks.iter().map(|chunk| chunk.thousand)
    }

    /// The chunk of a thousands.
    pub fn chunk(&self, thousand: u32) -> Option<&Arc<Chunk<D>>> {
        if let Some(chunk) = self.chunks.get(thousand as usize)
            && chunk.thousand == thousand
        {
            return Some(chunk);
        }
        self.chunks
            .binary_search_by_key(&thousand, |chunk| chunk.thousand)
            .ok()
            .and_then(|index| self.chunks.get(index))
    }

    /// Its chunks, in ID order.
    pub fn chunks(&self) -> &[Arc<Chunk<D>>] {
        &self.chunks
    }

    /// A digest over its chunks' digests (D50, per chunk).
    pub const fn digest(&self) -> u64 {
        self.digest
    }

    /// Whether both hold the very same chunks (the same allocations).
    pub fn same_chunks(&self, other: &Self) -> bool {
        self.chunks.len() == other.chunks.len() && self.chunks.iter().zip(&other.chunks).all(|(a, b)| Arc::ptr_eq(a, b))
    }

    /// This table with every chunk equal to one of `other`'s replaced by `other`'s (a rollback gets its chunks back).
    pub fn sharing(&self, other: &Self) -> Self
    where
        D: Same,
    {
        let chunks = self
            .chunks
            .iter()
            .map(|chunk| match other.chunk(chunk.thousand) {
                Some(theirs) if Arc::ptr_eq(chunk, theirs) || (chunk.path == theirs.path && chunk.same(theirs)) => {
                    Arc::clone(theirs)
                }
                _ => Arc::clone(chunk),
            })
            .collect();
        Self::new(chunks)
    }
}

impl<D: Same> Same for Chunk<D> {
    /// Equal definitions on the same lines (the lines name the place of a later problem, so a chunk that took another's
    /// place must have them right).
    fn same(&self, other: &Self) -> bool {
        self.lines == other.lines
            && self.rows.len() == other.rows.len()
            && self.rows.iter().zip(&other.rows).all(|(a, b)| a.same(b))
    }
}

/// Calls `each` with every ID of either table and its definitions, in ID order, skipping the chunks both share (the
/// diff of D58: equality computed per changed chunk).
pub fn join<'a, D: Definition>(
    old: &'a ChunkedTable<D>,
    new: &'a ChunkedTable<D>,
    mut each: impl FnMut(D::Id, Option<&'a D>, Option<&'a D>),
) where
    D::Id: NumberedId,
{
    let mut thousands: Vec<u32> = old
        .chunks
        .iter()
        .chain(new.chunks.iter())
        .map(|chunk| chunk.thousand)
        .collect();
    thousands.sort_unstable();
    thousands.dedup();
    for thousand in thousands {
        let (a, b) = (old.chunk(thousand), new.chunk(thousand));
        if let (Some(a), Some(b)) = (a, b)
            && Arc::ptr_eq(a, b)
        {
            continue;
        }
        let rows = |chunk: Option<&'a Arc<Chunk<D>>>| chunk.map_or(&[][..], |chunk| &chunk.rows[..]);
        let (mut a, mut b) = (rows(a).iter().peekable(), rows(b).iter().peekable());
        loop {
            match (a.peek(), b.peek()) {
                (None, None) => break,
                (Some(x), Some(y)) if x.id() == y.id() => {
                    each(x.id(), Some(x), Some(y));
                    a.next();
                    b.next();
                }
                (Some(x), y) if y.is_none_or(|y| x.id() < y.id()) => {
                    each(x.id(), Some(x), None);
                    a.next();
                }
                (_, Some(y)) => {
                    each(y.id(), None, Some(y));
                    b.next();
                }
                (Some(_), None) => break,
            }
        }
    }
}
