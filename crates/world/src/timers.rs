//! [`Timers`]: what is due when, in a fixed order.

use crate::slab::{Slab, SlabKey};
use crate::time::GameTime;
use core::cmp::Reverse;
use std::collections::BinaryHeap;

/// A scheduled timer, to cancel it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct TimerKey(SlabKey);

/// One entry of the queue: when, the order of scheduling (ties fire in that order), and the slot of the payload.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Due {
    at: GameTime,
    sequence: u64,
    key: SlabKey,
}

/// Timers carrying a payload `T`, fired in deadline order; timers with the same deadline fire in the order they were
/// scheduled, so a run is the same every time.
///
/// A min-heap of deadlines over a [`Slab`] of payloads. Cancelling removes the payload at once and leaves its heap
/// entry to be skipped when it surfaces; the heap is rebuilt when such entries outnumber the live ones, so it stays
/// bounded by twice the live timers. Warm, scheduling and firing allocate nothing.
#[derive(Debug)]
pub struct Timers<T> {
    heap: BinaryHeap<Reverse<Due>>,
    payloads: Slab<T>,
    sequence: u64,
    /// Heap entries whose payload was cancelled.
    stale: usize,
}

impl<T> Default for Timers<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> Timers<T> {
    /// No timers.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            heap: BinaryHeap::new(),
            payloads: Slab::new(),
            sequence: 0,
            stale: 0,
        }
    }

    /// Fires `payload` at `at` (at once, at the next run, if `at` has passed).
    pub fn schedule(&mut self, at: GameTime, payload: T) -> TimerKey {
        let key = self.payloads.insert(payload);
        self.sequence += 1;
        self.heap.push(Reverse(Due {
            at,
            sequence: self.sequence,
            key,
        }));
        TimerKey(key)
    }

    /// Cancels a timer that has not fired, and returns its payload.
    pub fn cancel(&mut self, key: TimerKey) -> Option<T> {
        let payload = self.payloads.remove(key.0)?;
        self.stale += 1;
        if self.stale > self.payloads.len() + 64 {
            let payloads = &self.payloads;
            self.heap.retain(|Reverse(due)| payloads.contains(due.key));
            self.stale = 0;
        }
        Some(payload)
    }

    /// Whether a timer is still scheduled (it has neither fired nor been cancelled).
    #[must_use]
    pub fn contains(&self, key: TimerKey) -> bool {
        self.payloads.contains(key.0)
    }

    /// The deadline of the next timer, if any.
    pub fn next_deadline(&mut self) -> Option<GameTime> {
        self.skip_stale();
        self.heap.peek().map(|Reverse(due)| due.at)
    }

    /// The next timer due at `now` (deadline at or before it), with its deadline; `None` when nothing is due.
    pub fn pop_due(&mut self, now: GameTime) -> Option<(GameTime, T)> {
        self.skip_stale();
        let Reverse(due) = *self.heap.peek()?;
        if due.at > now {
            return None;
        }
        self.heap.pop();
        let payload = self.payloads.remove(due.key)?;
        Some((due.at, payload))
    }

    /// Every scheduled timer with its deadline and payload, in the order they will fire (deadline, then scheduling
    /// order). Allocates the list: for a snapshot of the shard (the recorder), not for a step.
    #[must_use]
    pub fn pending(&self) -> Vec<(GameTime, TimerKey, &T)> {
        let mut due: Vec<&Due> = self
            .heap
            .iter()
            .map(|Reverse(due)| due)
            .filter(|due| self.payloads.contains(due.key))
            .collect();
        due.sort_unstable();
        due.into_iter()
            .filter_map(|due| Some((due.at, TimerKey(due.key), self.payloads.get(due.key)?)))
            .collect()
    }

    /// How many timers are scheduled.
    #[must_use]
    pub const fn len(&self) -> usize {
        self.payloads.len()
    }

    /// Whether no timer is scheduled.
    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.payloads.is_empty()
    }

    /// The bytes it holds on the heap (not what the payloads own themselves).
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        self.heap.capacity() * size_of::<Reverse<Due>>() + self.payloads.heap_bytes()
    }

    /// Drops the cancelled entries at the top of the heap.
    fn skip_stale(&mut self) {
        while let Some(Reverse(due)) = self.heap.peek() {
            if self.payloads.contains(due.key) {
                return;
            }
            self.heap.pop();
            self.stale = self.stale.saturating_sub(1);
        }
    }
}
