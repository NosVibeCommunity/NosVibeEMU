//! [`Inventory`]: what a character carries and wears, and the moves between its places, as pure functions on it
//! (`docs/spec/items/instances.md` §3).

use crate::items::events::{ItemEvent, PendingEvent};
use crate::items::instance::ItemInstance;
use core::fmt;
use ids::{EquipSlot, ItemInstanceId, PartnerPart, Pocket, SkillVnum};

/// How many slots a pocket has: the content's ([`content::POCKET_SLOTS`], which checks the starting items against it).
pub const POCKET_SLOTS: u8 = content::POCKET_SLOTS;

/// How many tattoos a character has at most.
pub const TATTOO_SLOTS: usize = 2;

/// Where an item is: a slot of a pocket, worn in an equipment slot, or worn by one of the character's partners.
///
/// Ordered pockets first (by pocket code, then slot), then worn slots by code, then the partners' places by partner
/// slot and part: the order of every walk over an inventory, of its saved rows and of a recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ItemPlace {
    /// A slot of a pocket, below [`POCKET_SLOTS`].
    Pocket(Pocket, u8),
    /// Worn.
    Worn(EquipSlot),
    /// Worn by the partner in slot `mate` of the character's partners ([`crate::CompanionRef::partner`]), in `part`
    /// (D118; the moves to and from it are the inventory system's partner rules, task 6.5).
    Partner {
        /// The partner's slot.
        mate: u8,
        /// The part it wears the item in.
        part: PartnerPart,
    },
}

impl ItemPlace {
    /// Its pocket, if it is in one.
    #[must_use]
    pub const fn pocket(self) -> Option<Pocket> {
        match self {
            Self::Pocket(pocket, _) => Some(pocket),
            Self::Worn(_) | Self::Partner { .. } => None,
        }
    }

    /// Whether it is a place an inventory has: a worn slot, a pocket slot below [`POCKET_SLOTS`], or a part of a
    /// partner slot below the storage bound ([`crate::CompanionKind::max_slots`]).
    #[must_use]
    pub const fn exists(self) -> bool {
        match self {
            Self::Pocket(_, slot) => slot < POCKET_SLOTS,
            Self::Worn(_) => true,
            Self::Partner { mate, .. } => mate < crate::CompanionKind::Partner.max_slots(),
        }
    }
}

impl fmt::Display for ItemPlace {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Pocket(pocket, slot) => write!(f, "{} {slot}", pocket.name()),
            Self::Worn(slot) => write!(f, "worn {}", slot.name()),
            Self::Partner { mate, part } => write!(f, "partner {mate} {}", part.name()),
        }
    }
}

/// A tattoo: a tattoo skill at a level, 0 to 9 (`docs/plan/phase-4.md`, "GM commands").
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Tattoo {
    /// The tattoo skill.
    pub skill: SkillVnum,
    /// Its level.
    pub level: u8,
}

impl Tattoo {
    /// The highest tattoo level.
    pub const MAX_LEVEL: u8 = 9;
}

/// Why an item could not be put somewhere.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlaceError {
    /// The place does not exist (a pocket slot at or above [`POCKET_SLOTS`]).
    NoSuchPlace,
    /// Something is there already.
    Taken,
    /// The inventory holds an item with the same number already.
    DuplicateId,
    /// An amount of 0.
    NoAmount,
}

/// Why a move did nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveError {
    /// The place does not exist.
    NoSuchPlace,
    /// Nothing is at the place moved from.
    Empty,
    /// The place moved from and the place moved to are the same.
    SamePlace,
    /// The pocket has no free slot.
    Full,
    /// The amount is 0, or more than the item holds (or, for a split, all of it).
    Amount,
    /// The items cannot share a stack (another kind or other values), or the stack moved to is full.
    NotStackable,
    /// Something is at the place a split goes to.
    Taken,
    /// An item with lines cannot be split.
    HasLines,
}

/// What a move did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Moved {
    /// The item moved to a free place.
    Moved,
    /// The item swapped places with the one that was there.
    Swapped,
}

/// What [`Inventory::merge`] did.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Merged {
    /// How many moved onto the stack.
    pub moved: u16,
    /// Whether the stack moved from is gone (all of it moved): its item no longer exists.
    pub emptied: bool,
}

/// Where [`Inventory::add`] put an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Added {
    /// Onto an equal stack, which holds this item's amount now; the added instance's number is not used.
    Stacked {
        /// The stack's place.
        place: ItemPlace,
        /// The stack's item.
        item: ItemInstanceId,
    },
    /// Into a free slot, as its own item.
    New {
        /// Its place.
        place: ItemPlace,
    },
}

/// An inventory as a save writes it, a recording keeps it, and a character enters the world with it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct ItemsSnapshot {
    /// Every item with its place.
    pub items: Vec<(ItemPlace, ItemInstance)>,
    /// The tattoos.
    pub tattoos: [Option<Tattoo>; TATTOO_SLOTS],
    /// The events not known to be stored, in the order logged.
    pub events: Vec<PendingEvent>,
}

impl ItemsSnapshot {
    /// The bytes it holds on the heap: its lists (as allocated), each item's lines and each event's texts.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.items.capacity() * size_of::<(ItemPlace, ItemInstance)>()
            + self.items.iter().map(|(_, item)| item.heap_bytes()).sum::<usize>()
            + self.events.capacity() * size_of::<PendingEvent>()
            + self
                .events
                .iter()
                .map(|pending| pending.event.heap_bytes())
                .sum::<usize>()
    }
}

/// What a character carries and wears, and its tattoos: one list of items sorted by place, so it costs per item held
/// (a pocket slot holds no memory while empty), and every move is a change of place within that list: nothing is
/// allocated to move, swap, merge, wear or take off; only an item that did not exist before (a creation, a split) may
/// grow the list.
///
/// Every change is marked for the engine's next save ([`Inventory::is_changed`]); systems never clear it. Item events
/// ([`Inventory::log`]) wait here until a save that carries them is stored (`docs/spec/world/saves.md` §4).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Inventory {
    /// Every item with its place, sorted by place, each place once.
    items: Vec<(ItemPlace, ItemInstance)>,
    tattoos: [Option<Tattoo>; TATTOO_SLOTS],
    /// The item events not known to be stored yet, in the order they were logged.
    events: Vec<PendingEvent>,
    /// Whether something changed since the last snapshot.
    changed: bool,
}

impl Inventory {
    /// An empty inventory.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            items: Vec::new(),
            tattoos: [None; TATTOO_SLOTS],
            events: Vec::new(),
            changed: false,
        }
    }

    /// An inventory as stored: its items at their places, its tattoos, and the events of an older session still to
    /// be stored (a takeover hands them over; the engine then marks it changed, so they are saved). Not marked
    /// changed.
    ///
    /// # Errors
    /// [`PlaceError`] when a place does not exist or is given twice, a number is given twice, or an amount is 0.
    pub fn restore(stored: ItemsSnapshot) -> Result<Self, PlaceError> {
        let ItemsSnapshot {
            mut items,
            tattoos,
            events,
        } = stored;
        items.sort_by_key(|(place, _)| *place);
        let mut ids: Vec<ItemInstanceId> = items.iter().map(|(_, item)| item.id).collect();
        ids.sort_unstable();
        if items.iter().any(|(place, _)| !place.exists()) {
            return Err(PlaceError::NoSuchPlace);
        }
        if items.windows(2).any(|pair| pair[0].0 == pair[1].0) {
            return Err(PlaceError::Taken);
        }
        if ids.windows(2).any(|pair| pair[0] == pair[1]) {
            return Err(PlaceError::DuplicateId);
        }
        if items.iter().any(|(_, item)| item.amount == 0) {
            return Err(PlaceError::NoAmount);
        }
        Ok(Self {
            items,
            tattoos,
            events,
            changed: false,
        })
    }

    /// Everything a save writes or a recording keeps: the items, the tattoos and the events waiting to be stored.
    #[must_use]
    pub fn snapshot(&self) -> ItemsSnapshot {
        ItemsSnapshot {
            items: self.items.clone(),
            tattoos: self.tattoos,
            events: self.events.clone(),
        }
    }

    /// Every item with its place, in place order.
    pub fn items(&self) -> impl ExactSizeIterator<Item = (ItemPlace, &ItemInstance)> {
        self.items.iter().map(|(place, item)| (*place, item))
    }

    /// The items of a pocket, by slot.
    pub fn pocket(&self, pocket: Pocket) -> impl Iterator<Item = (u8, &ItemInstance)> {
        self.items.iter().filter_map(move |(place, item)| match *place {
            ItemPlace::Pocket(p, slot) if p == pocket => Some((slot, item)),
            _ => None,
        })
    }

    /// The worn items, by slot.
    pub fn worn(&self) -> impl Iterator<Item = (EquipSlot, &ItemInstance)> {
        let start = self
            .items
            .partition_point(|(place, _)| matches!(place, ItemPlace::Pocket(..)));
        self.items
            .get(start..)
            .unwrap_or(&[])
            .iter()
            .filter_map(|(place, item)| match *place {
                ItemPlace::Worn(slot) => Some((slot, item)),
                ItemPlace::Pocket(..) | ItemPlace::Partner { .. } => None,
            })
    }

    /// The items the partner in slot `mate` wears, by part.
    pub fn partner(&self, mate: u8) -> impl Iterator<Item = (PartnerPart, &ItemInstance)> {
        let start = self
            .items
            .partition_point(|(place, _)| !matches!(place, ItemPlace::Partner { mate: m, .. } if *m >= mate));
        self.items
            .get(start..)
            .unwrap_or(&[])
            .iter()
            .map_while(move |(place, item)| match *place {
                ItemPlace::Partner { mate: m, part } if m == mate => Some((part, item)),
                _ => None,
            })
    }

    /// How many items it holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.items.len()
    }

    /// Whether it holds no item.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.items.is_empty()
    }

    fn index(&self, place: ItemPlace) -> Result<usize, usize> {
        self.items.binary_search_by_key(&place, |(p, _)| *p)
    }

    /// The item at a place.
    #[must_use]
    pub fn get(&self, place: ItemPlace) -> Option<&ItemInstance> {
        self.index(place)
            .ok()
            .and_then(|i| self.items.get(i))
            .map(|(_, item)| item)
    }

    /// The item at a place, to change its values (marks the inventory changed). Its number must stay.
    pub fn get_mut(&mut self, place: ItemPlace) -> Option<&mut ItemInstance> {
        let index = self.index(place).ok()?;
        self.changed = true;
        self.items.get_mut(index).map(|(_, item)| item)
    }

    /// Where the item with this number is.
    #[must_use]
    pub fn find(&self, id: ItemInstanceId) -> Option<ItemPlace> {
        self.items
            .iter()
            .find(|(_, item)| item.id == id)
            .map(|(place, _)| *place)
    }

    /// The worn item of a slot.
    #[must_use]
    pub fn worn_in(&self, slot: EquipSlot) -> Option<&ItemInstance> {
        self.get(ItemPlace::Worn(slot))
    }

    /// The first free slot of a pocket, if any.
    #[must_use]
    pub fn first_free(&self, pocket: Pocket) -> Option<u8> {
        // The pocket's items are one sorted run of the list: the first gap in their slots.
        let mut next = 0u8;
        for (slot, _) in self.pocket(pocket) {
            if slot != next {
                break;
            }
            next += 1;
        }
        (next < POCKET_SLOTS).then_some(next)
    }

    /// Puts an item at a free place.
    ///
    /// # Errors
    /// [`PlaceError`] when the place does not exist or is taken, the item's number is in the inventory already, or
    /// its amount is 0. Nothing changes then.
    pub fn insert(&mut self, place: ItemPlace, item: ItemInstance) -> Result<(), PlaceError> {
        if !place.exists() {
            return Err(PlaceError::NoSuchPlace);
        }
        if item.amount == 0 {
            return Err(PlaceError::NoAmount);
        }
        if self.find(item.id).is_some() {
            return Err(PlaceError::DuplicateId);
        }
        let Err(at) = self.index(place) else {
            return Err(PlaceError::Taken);
        };
        self.items.insert(at, (place, item));
        self.changed = true;
        Ok(())
    }

    /// Takes the item at a place out (destroyed, or handed to another owner).
    pub fn remove(&mut self, place: ItemPlace) -> Option<ItemInstance> {
        let index = self.index(place).ok()?;
        self.changed = true;
        Some(self.items.remove(index).1)
    }

    /// Adds a new item to `pocket`: onto the first equal stack with room for all of it, else into the first free
    /// slot, whichever comes first in slot order (`stack`: how many one slot holds, the definition's).
    ///
    /// Source: reference server, its check for room (the first slot that is free or holds the same item with room for
    /// the whole amount). Ours: an equal stack also has the same values ([`ItemInstance::stacks_with`]).
    ///
    /// # Errors
    /// [`MoveError::Full`] when no slot takes it; [`MoveError::Amount`] for an amount of 0 or above `stack`. Nothing
    /// changes then.
    pub fn add(&mut self, item: ItemInstance, pocket: Pocket, stack: u16) -> Result<Added, MoveError> {
        if item.amount == 0 || item.amount > stack.max(1) {
            return Err(MoveError::Amount);
        }
        let mut free = 0u8;
        let mut stacked = None;
        for (index, (place, held)) in self.items.iter().enumerate() {
            let ItemPlace::Pocket(p, slot) = *place else { continue };
            if p != pocket {
                continue;
            }
            if slot != free {
                break;
            }
            if held.stacks_with(&item) && u32::from(held.amount) + u32::from(item.amount) <= u32::from(stack) {
                stacked = Some(index);
                break;
            }
            free += 1;
        }
        if let Some(index) = stacked
            && let Some((place, held)) = self.items.get_mut(index)
        {
            held.amount += item.amount;
            self.changed = true;
            return Ok(Added::Stacked {
                place: *place,
                item: held.id,
            });
        }
        if free >= POCKET_SLOTS {
            return Err(MoveError::Full);
        }
        let place = ItemPlace::Pocket(pocket, free);
        self.insert(place, item).map_err(|_| MoveError::Full)?;
        Ok(Added::New { place })
    }

    /// Moves the item at `from` to `to`: into it when it is free, else the two swap places. Wearing an item is a
    /// move from a pocket to a worn slot (a worn item there goes to the freed pocket slot), taking one off the move
    /// back; which moves the game allows is its rules' (`docs/spec/items/instances.md` §3).
    ///
    /// # Errors
    /// [`MoveError`] when a place does not exist, `from` is empty, or both are the same. Nothing changes then.
    pub fn move_item(&mut self, from: ItemPlace, to: ItemPlace) -> Result<Moved, MoveError> {
        if !from.exists() || !to.exists() {
            return Err(MoveError::NoSuchPlace);
        }
        if from == to {
            return Err(MoveError::SamePlace);
        }
        let source = self.index(from).map_err(|_| MoveError::Empty)?;
        self.changed = true;
        match self.index(to) {
            Ok(target) => {
                // The places stay where they are in the list: only the items change places.
                let (low, high) = (source.min(target), source.max(target));
                let (head, tail) = self.items.split_at_mut(high);
                if let (Some(a), Some(b)) = (head.get_mut(low), tail.first_mut()) {
                    core::mem::swap(&mut a.1, &mut b.1);
                }
                Ok(Moved::Swapped)
            }
            Err(_) => {
                // Out and back in at its sorted place: the list keeps its length, so nothing is allocated.
                let (_, item) = self.items.remove(source);
                let at = self.index(to).unwrap_or_else(|at| at);
                self.items.insert(at, (to, item));
                Ok(Moved::Moved)
            }
        }
    }

    /// Takes off the item worn in `slot`, into the first free slot of `pocket` (its definition's).
    ///
    /// # Errors
    /// [`MoveError::Empty`] when nothing is worn there; [`MoveError::Full`] when the pocket has no free slot.
    pub fn take_off(&mut self, slot: EquipSlot, pocket: Pocket) -> Result<u8, MoveError> {
        if self.worn_in(slot).is_none() {
            return Err(MoveError::Empty);
        }
        let free = self.first_free(pocket).ok_or(MoveError::Full)?;
        self.move_item(ItemPlace::Worn(slot), ItemPlace::Pocket(pocket, free))?;
        Ok(free)
    }

    /// Splits `amount` off the stack at `from` into the free place `to`, as a new item numbered `id` with the same
    /// values.
    ///
    /// # Errors
    /// [`MoveError`] when a place does not exist, `from` is empty, `to` is taken, `amount` is 0 or not less than the
    /// stack, the item has lines, or `id` is in the inventory already. Nothing changes then.
    pub fn split(&mut self, from: ItemPlace, to: ItemPlace, amount: u16, id: ItemInstanceId) -> Result<(), MoveError> {
        if !from.exists() || !to.exists() {
            return Err(MoveError::NoSuchPlace);
        }
        if from == to {
            return Err(MoveError::SamePlace);
        }
        let source = self.get(from).ok_or(MoveError::Empty)?;
        if self.get(to).is_some() {
            return Err(MoveError::Taken);
        }
        if amount == 0 || amount >= source.amount {
            return Err(MoveError::Amount);
        }
        if source.lines.is_some() {
            return Err(MoveError::HasLines);
        }
        if self.find(id).is_some() {
            return Err(MoveError::Taken);
        }
        let mut part = source.clone();
        part.id = id;
        part.amount = amount;
        if let Some(source) = self.get_mut(from) {
            source.amount -= amount;
        }
        self.insert(to, part).map_err(|_| MoveError::Taken)
    }

    /// Moves `amount` of the stack at `from` onto the equal stack at `to`, as much as fits under `stack` (the
    /// definition's stack size); a stack moved from entirely is gone.
    ///
    /// Source: reference server, its item move (the same item onto a stack fills it up to the stack size; what does
    /// not fit stays).
    ///
    /// # Errors
    /// [`MoveError`] when a place does not exist or is empty, both are the same, `amount` is 0 or more than `from`
    /// holds, the two cannot share a stack, or the stack moved to is full. Nothing changes then.
    pub fn merge(&mut self, from: ItemPlace, to: ItemPlace, amount: u16, stack: u16) -> Result<Merged, MoveError> {
        if !from.exists() || !to.exists() {
            return Err(MoveError::NoSuchPlace);
        }
        if from == to {
            return Err(MoveError::SamePlace);
        }
        let (Some(source), Some(target)) = (self.get(from), self.get(to)) else {
            return Err(MoveError::Empty);
        };
        if amount == 0 || amount > source.amount {
            return Err(MoveError::Amount);
        }
        if !source.stacks_with(target) {
            return Err(MoveError::NotStackable);
        }
        let room = stack.saturating_sub(target.amount);
        let moved = amount.min(room);
        if moved == 0 {
            return Err(MoveError::NotStackable);
        }
        let emptied = moved == source.amount;
        if let Some(target) = self.get_mut(to) {
            target.amount += moved;
        }
        if emptied {
            self.remove(from);
        } else if let Some(source) = self.get_mut(from) {
            source.amount -= moved;
        }
        Ok(Merged { moved, emptied })
    }

    /// The two tattoos.
    #[must_use]
    pub const fn tattoos(&self) -> &[Option<Tattoo>; TATTOO_SLOTS] {
        &self.tattoos
    }

    /// Sets a tattoo slot (`None` clears it).
    ///
    /// # Panics
    /// Never: an index at or above [`TATTOO_SLOTS`] changes nothing.
    pub fn set_tattoo(&mut self, index: usize, tattoo: Option<Tattoo>) {
        if let Some(slot) = self.tattoos.get_mut(index) {
            *slot = tattoo;
            self.changed = true;
        }
    }

    /// Logs an item event; it is saved with the character's next save.
    pub fn log(&mut self, event: ItemEvent) {
        self.events.push(PendingEvent { event, key: None });
        self.changed = true;
    }

    /// The events not known to be stored yet, in the order they were logged.
    #[must_use]
    pub fn events(&self) -> &[PendingEvent] {
        &self.events
    }

    /// Whether something changed since the last snapshot (an item, a tattoo, an event).
    #[must_use]
    pub const fn is_changed(&self) -> bool {
        self.changed
    }

    /// Marks it changed, so the next save writes it (a restored recording's state).
    pub const fn mark_changed(&mut self) {
        self.changed = true;
    }

    /// For the engine's save ([`crate::World::take_items_snapshot`]): clears the change mark and gives each event not
    /// yet carried by a snapshot its key in the snapshot of `version` (its number, then the order among those), so a
    /// later snapshot carrying it again stores it once (`docs/spec/world/saves.md` §4).
    pub(crate) fn take_snapshot(&mut self, version: u64) {
        self.changed = false;
        let mut seq = 0u32;
        for pending in &mut self.events {
            if pending.key.is_none() {
                pending.key = Some((version, seq));
                seq += 1;
            }
        }
    }

    /// For the engine's save ([`crate::World::items_stored`]): a snapshot is stored and no later one was sent, so
    /// every event a snapshot carried is stored; they are dropped. The events logged since stay.
    pub(crate) fn events_stored(&mut self) {
        self.events.retain(|pending| pending.key.is_none());
    }

    /// The bytes it holds on the heap: its list of items (as allocated), each item's lines, and its events.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.items.capacity() * size_of::<(ItemPlace, ItemInstance)>()
            + self.items.iter().map(|(_, item)| item.heap_bytes()).sum::<usize>()
            + self.events.capacity() * size_of::<PendingEvent>()
            + self
                .events
                .iter()
                .map(|pending| pending.event.heap_bytes())
                .sum::<usize>()
    }
}
