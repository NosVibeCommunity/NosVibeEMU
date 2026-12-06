//! [`Slab`]: a table of values addressed by keys that carry a generation, so a key kept after its value was removed
//! never reaches the value that later takes its place.

/// The address of a value in a [`Slab`]: its slot and the slot's generation when the value was inserted.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct SlabKey {
    index: u32,
    generation: u32,
}

impl SlabKey {
    /// The key of slot `index` at `generation`: for a table rebuilt from a recording ([`Slab::prepare_layout`]),
    /// never to forge a key into a live table.
    #[must_use]
    pub const fn new(index: u32, generation: u32) -> Self {
        Self { index, generation }
    }

    /// The slot.
    #[must_use]
    pub const fn index(self) -> u32 {
        self.index
    }

    /// The generation of the slot when the value was inserted.
    #[must_use]
    pub const fn generation(self) -> u32 {
        self.generation
    }
}

impl core::fmt::Display for SlabKey {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "{}#{}", self.index, self.generation)
    }
}

/// Why [`Slab::prepare_layout`] refused a layout.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SlabLayoutError {
    /// The slab already has slots.
    NotEmpty,
    /// The occupied slots are not in ascending order.
    Unordered,
    /// A slot is missing, listed twice, or beyond the slot count.
    Slots,
}

impl core::fmt::Display for SlabLayoutError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.write_str(match self {
            Self::NotEmpty => "the table is not empty",
            Self::Unordered => "the occupied slots are not in slot order",
            Self::Slots => "the slots are not each listed once as occupied or free",
        })
    }
}

impl std::error::Error for SlabLayoutError {}

#[derive(Debug)]
struct Slot<T> {
    generation: u32,
    value: Option<T>,
}

/// Values in slots, each addressed by a [`SlabKey`].
///
/// Deterministic: a freed slot is reused last-freed first, and iteration is in slot order, so the same operations give
/// the same keys and the same order on every run. Removing a value bumps its slot's generation, so the old key misses.
/// Once warm (as many slots as values at the peak), inserting and removing allocate nothing.
#[derive(Debug)]
pub struct Slab<T> {
    slots: Vec<Slot<T>>,
    free: Vec<u32>,
    len: usize,
}

impl<T> Default for Slab<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Slab<T> {
    /// An empty slab.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            slots: Vec::new(),
            free: Vec::new(),
            len: 0,
        }
    }

    /// Stores `value` and returns its key.
    ///
    /// # Panics
    /// When the slab already holds `u32::MAX` slots (far beyond anything a shard holds).
    pub fn insert(&mut self, value: T) -> SlabKey {
        self.len += 1;
        if let Some(index) = self.free.pop()
            && let Some(slot) = self.slots.get_mut(index as usize)
        {
            slot.value = Some(value);
            return SlabKey {
                index,
                generation: slot.generation,
            };
        }
        let index = u32::try_from(self.slots.len()).expect("a slab holds fewer than 2^32 slots");
        self.slots.push(Slot {
            generation: 0,
            value: Some(value),
        });
        SlabKey { index, generation: 0 }
    }

    /// Removes the value of `key`, if it is still there.
    pub fn remove(&mut self, key: SlabKey) -> Option<T> {
        let slot = self.slots.get_mut(key.index as usize)?;
        if slot.generation != key.generation {
            return None;
        }
        let value = slot.value.take()?;
        slot.generation = slot.generation.wrapping_add(1);
        self.free.push(key.index);
        self.len -= 1;
        Some(value)
    }

    /// The value of `key`.
    #[must_use]
    pub fn get(&self, key: SlabKey) -> Option<&T> {
        let slot = self.slots.get(key.index as usize)?;
        (slot.generation == key.generation).then_some(slot.value.as_ref())?
    }

    /// The value of `key`, to change.
    #[must_use]
    pub fn get_mut(&mut self, key: SlabKey) -> Option<&mut T> {
        let slot = self.slots.get_mut(key.index as usize)?;
        (slot.generation == key.generation).then_some(slot.value.as_mut())?
    }

    /// Whether `key` still addresses a value.
    #[must_use]
    pub fn contains(&self, key: SlabKey) -> bool {
        self.get(key).is_some()
    }

    /// How many values.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.len
    }

    /// Whether there is none.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// Every value with its key, in slot order.
    pub fn iter(&self) -> impl Iterator<Item = (SlabKey, &T)> {
        self.slots.iter().zip(0u32..).filter_map(|(slot, index)| {
            let key = SlabKey {
                index,
                generation: slot.generation,
            };
            slot.value.as_ref().map(|value| (key, value))
        })
    }

    /// The first value in slot order after the slot of `after` (from the first slot when `None`), with its key: a walk
    /// of the table that holds no borrow between two steps, so the caller may change the world in between (a value
    /// inserted behind the walk is not met; one inserted ahead is).
    #[must_use]
    pub fn next_after(&self, after: Option<SlabKey>) -> Option<(SlabKey, &T)> {
        let start = after.map_or(0, |key| key.index.saturating_add(1));
        let slots = self.slots.get(usize::try_from(start).ok()?..)?;
        slots.iter().zip(start..).find_map(|(slot, index)| {
            let key = SlabKey {
                index,
                generation: slot.generation,
            };
            slot.value.as_ref().map(|value| (key, value))
        })
    }

    /// Every value with its key, in slot order, to change.
    pub fn iter_mut(&mut self) -> impl Iterator<Item = (SlabKey, &mut T)> {
        self.slots.iter_mut().zip(0u32..).filter_map(|(slot, index)| {
            let key = SlabKey {
                index,
                generation: slot.generation,
            };
            slot.value.as_mut().map(|value| (key, value))
        })
    }

    /// The free slots with the generation a value put there gets, in free-list order: the next insert takes the
    /// last. With the keys of the values, this is everything that decides the keys of later inserts and the order of
    /// iteration (a recording's snapshot keeps it). Allocates the list.
    #[must_use]
    pub fn free_slots(&self) -> Vec<SlabKey> {
        self.free
            .iter()
            .map(|&index| SlabKey {
                index,
                generation: self.slots.get(index as usize).map_or(0, |slot| slot.generation),
            })
            .collect()
    }

    /// Lays out an empty slab as another one was: the next `occupied.len()` inserts take the slots of `occupied` in
    /// order and return exactly those keys; after them the free list is `free` ([`Slab::free_slots`]), each free
    /// slot at its generation. Together, every slot from 0 up must be listed once, and `occupied` in slot order (the
    /// order a snapshot lists values in).
    ///
    /// # Errors
    /// [`SlabLayoutError`] when the slab has slots already or the layout contradicts itself.
    pub fn prepare_layout(&mut self, occupied: &[SlabKey], free: &[SlabKey]) -> Result<(), SlabLayoutError> {
        if !self.slots.is_empty() {
            return Err(SlabLayoutError::NotEmpty);
        }
        if occupied
            .windows(2)
            .any(|pair| matches!(pair, [a, b] if a.index >= b.index))
        {
            return Err(SlabLayoutError::Unordered);
        }
        let count = occupied.len() + free.len();
        let mut generations: Vec<Option<u32>> = vec![None; count];
        for key in occupied.iter().chain(free) {
            match generations.get_mut(key.index as usize) {
                Some(slot @ None) => *slot = Some(key.generation),
                _ => return Err(SlabLayoutError::Slots),
            }
        }
        self.slots = generations
            .into_iter()
            .map(|generation| Slot {
                generation: generation.unwrap_or(0),
                value: None,
            })
            .collect();
        // Inserts pop from the end: the occupied slots last, lowest first, then the free list as it was.
        self.free = free.iter().map(|key| key.index).collect();
        self.free.extend(occupied.iter().rev().map(|key| key.index));
        Ok(())
    }

    /// The bytes it holds on the heap for its slots and free list (not what the values own themselves).
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.slots.capacity() * size_of::<Slot<T>>() + self.free.capacity() * size_of::<u32>()
    }
}
