//! Item events: the append-only log of what happened to items (plan §9), as the world keeps them until they are saved.

use crate::time::GameTime;
use ids::{ItemInstanceId, ItemVnum};

/// What happened to an item.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemEventKind {
    /// It was made (a command, a character's starting set; later drops, crafting, shops).
    Created,
    /// It no longer exists (destroyed by its owner, merged away, used up).
    Destroyed,
    /// Its values changed (a command set its rarity, upgrade or lines).
    Changed,
}

impl ItemEventKind {
    /// Its name as stored (`item_events.kind`).
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Destroyed => "destroyed",
            Self::Changed => "changed",
        }
    }

    /// The kind of a stored name.
    #[must_use]
    pub fn from_name(name: &str) -> Option<Self> {
        Some(match name {
            "created" => Self::Created,
            "destroyed" => Self::Destroyed,
            "changed" => Self::Changed,
            _ => return None,
        })
    }
}

/// One item event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ItemEvent {
    /// When, in the shard's time (the host turns it into wall-clock time when it saves it).
    pub at: GameTime,
    /// What happened.
    pub kind: ItemEventKind,
    /// The item.
    pub item: ItemInstanceId,
    /// Its definition.
    pub vnum: ItemVnum,
    /// Its amount after the event (what was destroyed, for [`ItemEventKind::Destroyed`]).
    pub amount: u16,
    /// What did it: `command <name> by <character>`, `client b_i`, `start`, ...
    pub source: Box<str>,
    /// What else there is to say, as a JSON object's text (its values before and after a change, ...), if anything.
    pub detail: Option<Box<str>>,
}

impl ItemEvent {
    /// The bytes it holds on the heap.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.source.len() + self.detail.as_deref().map_or(0, str::len)
    }
}

/// An event waiting to be stored, with its key once a snapshot carried it: the version of that snapshot and its order
/// among the events that snapshot carried first. A later snapshot carries it again under the same key until one that
/// carried it is stored, and the store keeps one event per key (`docs/spec/world/saves.md` §4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PendingEvent {
    /// The event.
    pub event: ItemEvent,
    /// Its key, once a snapshot carried it: (save version, order).
    pub key: Option<(u64, u32)>,
}
