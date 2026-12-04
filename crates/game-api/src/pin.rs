//! Pins: a running activity keeps the content version it started with (plan §7.1, `docs/spec/content/reload.md` §4,
//! decision D51).
//!
//! A handler pins the step's version ([`crate::Ctx::pin`]) and keeps the [`PinKey`] in its live state; it reads the
//! pinned version through [`crate::Ctx::view_pinned`] (only the parts it declared `Pin`) until it lets go
//! ([`crate::Ctx::unpin`]). A commit never waits for a pin: the pinned version stays alive as long as the pin.

use content::{Content, ContentVersion};
use core::fmt;
use std::collections::BTreeMap;
use std::sync::Arc;
use world::GameTime;

/// A pin of a content version, held by live state: an ID, never the version itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct PinKey(u64);

impl PinKey {
    /// The key of a number (restoring a shard, tests).
    #[must_use]
    pub const fn new(number: u64) -> Self {
        Self(number)
    }

    /// Its number.
    #[must_use]
    pub const fn get(self) -> u64 {
        self.0
    }
}

impl fmt::Display for PinKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "pin {}", self.0)
    }
}

/// A pinned version: the version, the system that pinned it and when. Its debug text names the version, not what it
/// holds.
pub struct Pin {
    content: Arc<Content>,
    system: &'static str,
    since: GameTime,
}

impl fmt::Debug for Pin {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Pin")
            .field("version", &self.content.version())
            .field("system", &self.system)
            .field("since", &self.since)
            .finish()
    }
}

impl Pin {
    /// The version pinned.
    #[must_use]
    pub fn content(&self) -> &Content {
        &self.content
    }

    /// Its number.
    #[must_use]
    pub fn version(&self) -> ContentVersion {
        self.content.version()
    }

    /// The system that pinned it: the only one that reads it or lets it go.
    #[must_use]
    pub const fn system(&self) -> &'static str {
        self.system
    }

    /// When it was pinned (its age shows a leak in `content.status`).
    #[must_use]
    pub const fn since(&self) -> GameTime {
        self.since
    }
}

/// A shard's pins. What one call of system code pins or lets go is held back until the call returns, as its timers
/// are: kept when it succeeds ([`Pins::commit`]), undone when it panics ([`Pins::rollback`]). Allocates only when a
/// system pins.
#[derive(Debug)]
pub struct Pins {
    pins: BTreeMap<PinKey, Pin>,
    next: u64,
    /// Pinned during the call running now.
    added: Vec<PinKey>,
    /// Let go during the call running now.
    removed: Vec<(PinKey, Pin)>,
}

impl Default for Pins {
    fn default() -> Self {
        Self::new()
    }
}

impl Pins {
    /// No pins.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            pins: BTreeMap::new(),
            next: 1,
            added: Vec::new(),
            removed: Vec::new(),
        }
    }

    /// How many pins are held.
    #[must_use]
    pub fn len(&self) -> usize {
        self.pins.len()
    }

    /// Whether none is held.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.pins.is_empty()
    }

    /// A pin.
    #[must_use]
    pub fn get(&self, key: PinKey) -> Option<&Pin> {
        self.pins.get(&key)
    }

    /// Every pin, by key.
    pub fn iter(&self) -> impl Iterator<Item = (PinKey, &Pin)> {
        self.pins.iter().map(|(&key, pin)| (key, pin))
    }

    /// The key the next pin gets (a recording's snapshot keeps it: keys are never reused).
    #[must_use]
    pub const fn next_key(&self) -> PinKey {
        PinKey(self.next)
    }

    /// Puts back a pin a snapshot held, under its key, and makes `next` the next key (at least one past every key
    /// held). Restoring a shard only (`docs/spec/toolkit/recorder.md` §2); a pin already under `key` is replaced.
    pub fn restore(&mut self, key: PinKey, content: Arc<Content>, system: &'static str, since: GameTime, next: PinKey) {
        self.pins.insert(key, Pin { content, system, since });
        let last = self.pins.keys().next_back().map_or(0, |key| key.0);
        self.next = next.0.max(last.saturating_add(1)).max(self.next);
    }

    /// Makes `next` the next key, unless a held key is at or past it (restoring a shard with no pins).
    pub fn resume_at(&mut self, next: PinKey) {
        let last = self.pins.keys().next_back().map_or(0, |key| key.0);
        self.next = next.0.max(last.saturating_add(1));
    }

    pub(crate) fn pin(&mut self, content: &Arc<Content>, system: &'static str, since: GameTime) -> PinKey {
        let key = PinKey(self.next);
        self.next += 1;
        let pin = Pin {
            content: Arc::clone(content),
            system,
            since,
        };
        self.pins.insert(key, pin);
        self.added.push(key);
        key
    }

    pub(crate) fn unpin(&mut self, key: PinKey, system: &'static str) -> bool {
        if self.pins.get(&key).is_none_or(|pin| pin.system != system) {
            return false;
        }
        let Some(pin) = self.pins.remove(&key) else {
            return true;
        };
        // A pin made in this call and let go in it leaves nothing to undo: its making is cancelled.
        if let Some(at) = self.added.iter().position(|&added| added == key) {
            self.added.swap_remove(at);
        } else {
            self.removed.push((key, pin));
        }
        true
    }

    /// The call succeeded: its pins stand and the versions it let go are released.
    pub fn commit(&mut self) {
        self.added.clear();
        self.removed.clear();
    }

    /// The call failed: the ones it let go are back and the pins it made are let go (a pin it made and let go is in
    /// neither list).
    pub fn rollback(&mut self) {
        for (key, pin) in self.removed.drain(..) {
            self.pins.insert(key, pin);
        }
        for key in self.added.drain(..) {
            self.pins.remove(&key);
        }
    }
}
