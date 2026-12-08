//! [`Table`]: the definitions of one kind, in ID order.

/// A definition that a [`Table`] holds: it knows its own ID.
pub trait Definition {
    /// Its typed ID.
    type Id: Copy + Ord;

    /// Its ID.
    fn id(&self) -> Self::Id;
}

/// Whether two definitions are the same in every field, every part of the content they belong to. Crate-private: a
/// definition spans several parts (a map's grid and its attributes), and a reader outside the crate compares only the
/// part a view gives it (`docs/spec/content/reload.md` §3).
pub trait Same {
    /// Whether every field is equal.
    fn same(&self, other: &Self) -> bool;
}

/// The definitions of one kind, sorted by ID, every ID once. A lookup is a binary search; iteration is in ID order, so
/// everything that walks a table is deterministic.
///
/// Immutable and not `Clone`: a content version holds each table in an `Arc`, and a later version whose table is equal
/// (every definition the same) shares the same one.
#[derive(Debug)]
pub struct Table<D> {
    rows: Box<[D]>,
}

impl<D: Definition> Table<D> {
    /// A table of definitions already sorted by ID without repeats (the assembly checks this before).
    pub fn from_sorted(rows: Vec<D>) -> Self {
        debug_assert!(rows.windows(2).all(|pair| pair[0].id() < pair[1].id()));
        Self {
            rows: rows.into_boxed_slice(),
        }
    }

    /// No definition.
    pub fn empty() -> Self {
        Self { rows: Box::new([]) }
    }

    /// The definition at a position in ID order.
    pub fn row(&self, index: usize) -> Option<&D> {
        self.rows.get(index)
    }

    /// The position in ID order of the definition with this ID.
    pub fn position(&self, id: D::Id) -> Option<usize> {
        self.rows.binary_search_by(|row| row.id().cmp(&id)).ok()
    }

    /// The definition with this ID.
    #[must_use]
    pub fn get(&self, id: D::Id) -> Option<&D> {
        self.position(id).and_then(|index| self.rows.get(index))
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

impl<D: Same> Same for Table<D> {
    /// Whether both hold the same definitions.
    fn same(&self, other: &Self) -> bool {
        self.rows.len() == other.rows.len() && self.rows.iter().zip(&other.rows).all(|(a, b)| a.same(b))
    }
}

impl<'a, D: Definition> IntoIterator for &'a Table<D> {
    type Item = &'a D;
    type IntoIter = core::slice::Iter<'a, D>;

    fn into_iter(self) -> Self::IntoIter {
        self.iter()
    }
}

macro_rules! same_by_eq {
    ($($type:ty),*) => {$(
        impl Same for $type {
            fn same(&self, other: &Self) -> bool {
                self == other
            }
        }
    )*};
}

same_by_eq!(
    crate::Shells,
    crate::Runes,
    crate::Cellons,
    crate::Tattoos,
    crate::Classes,
    crate::Formula,
    crate::Progression,
    crate::Specialists,
    crate::Companions,
    crate::Dialogs,
    crate::Shops,
    crate::Recipes,
    crate::UpgradeRules,
    crate::SocialRules,
    crate::FamilyRules,
    crate::BazaarRules
);
