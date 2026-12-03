//! [`Table`]: the definitions of one kind, in ID order.

/// A definition that a [`Table`] holds: it knows its own ID.
pub trait Definition {
    /// Its typed ID.
    type Id: Copy + Ord;

    /// Its ID.
    fn id(&self) -> Self::Id;
}

/// The definitions of one kind, sorted by ID, every ID once. A lookup is a binary search; iteration is in ID order, so
/// everything that walks a table is deterministic.
///
/// Immutable and not `Clone`: a content version holds each table in an `Arc`, and a later version that does not
/// change the kind shares the same table.
#[derive(Debug)]
pub struct Table<D> {
    rows: Box<[D]>,
}

impl<D: Definition> Table<D> {
    /// A table of definitions already sorted by ID without repeats (the assembly checks this before).
    pub(crate) fn from_sorted(rows: Vec<D>) -> Self {
        debug_assert!(rows.windows(2).all(|pair| pair[0].id() < pair[1].id()));
        Self {
            rows: rows.into_boxed_slice(),
        }
    }

    /// The definition with this ID.
    #[must_use]
    pub fn get(&self, id: D::Id) -> Option<&D> {
        self.rows
            .binary_search_by(|row| row.id().cmp(&id))
            .ok()
            .and_then(|index| self.rows.get(index))
    }

    /// Whether a definition has this ID.
    #[must_use]
    pub fn contains(&self, id: D::Id) -> bool {
        self.get(id).is_some()
    }

    /// Every definition, in ID order.
    pub fn iter(&self) -> core::slice::Iter<'_, D> {
        self.rows.iter()
    }

    /// How many definitions.
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether there is none.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }
}

impl<'a, D: Definition> IntoIterator for &'a Table<D> {
    type Item = &'a D;
    type IntoIter = core::slice::Iter<'a, D>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}
