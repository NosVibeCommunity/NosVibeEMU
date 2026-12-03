//! The inbound queue of a session in the world: the packet lines its connection reads, on their way to the thread
//! that owns the character (Phase 2 decision D30, `docs/spec/connection/sessions.md` §5).
//!
//! The mirror of `net::Outbox`. The connection's task appends each line to one buffer ([`InboundSender::push`]); the
//! world swaps it for its own, already processed buffer ([`InboundReceiver::drain`]) and reads the batch without the
//! lock. Both buffers keep their capacity while the session is busy, so a warm session allocates nothing per packet;
//! once a burst is over, a buffer grown by it shrinks back to [`INBOUND_KEEP`].
//!
//! - **Wake once per burst.** The world is woken ([`Waker::wake_by_ref`]) only when the queue goes from empty to
//!   non-empty; lines that arrive before it drains join the same batch.
//! - **Bounded.** The lines queued cost their bytes plus [`LINE_COST`] each, and never more than the limit; a push
//!   that would pass it is refused ([`InboundError::Flooded`]) and the connection is closed (a flood). Neither
//!   buffer's capacity passes the limit.

use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::Waker;

/// The text bytes an idle buffer keeps: enough for the packets of a quiet moment.
pub const INBOUND_KEEP: usize = 1024;

/// What each line costs against the limit on top of its text: its end offset in the batch.
pub const LINE_COST: usize = size_of::<u32>();

/// Why a line was not queued.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InboundError {
    /// The line would take the queue past its limit: the client sends faster than the world reads (a flood). The
    /// queue is closed; the connection must end.
    Flooded,
    /// The world closed the queue (it dropped the session, or is gone).
    Closed,
}

impl std::fmt::Display for InboundError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Self::Flooded => "the client filled its inbound queue",
            Self::Closed => "the world closed the inbound queue",
        })
    }
}

impl std::error::Error for InboundError {}

/// Packet lines, in the order they arrived: one text buffer and the end of each line in it.
#[derive(Debug, Default)]
pub struct InboundBatch {
    text: String,
    ends: Vec<u32>,
}

impl InboundBatch {
    /// An empty batch; it allocates on first use.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            text: String::new(),
            ends: Vec::new(),
        }
    }

    /// How many lines it holds.
    #[must_use]
    pub fn len(&self) -> usize {
        self.ends.len()
    }

    /// Whether it holds no line.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ends.is_empty()
    }

    /// The lines, in order.
    pub fn lines(&self) -> impl ExactSizeIterator<Item = &str> + '_ {
        let mut start = 0;
        self.ends.iter().map(move |&end| {
            let end = end as usize;
            // Every end was recorded at a line boundary of `text`, so the range is in bounds and on char
            // boundaries; `get` keeps this panic-free all the same.
            let line = self.text.get(start..end).unwrap_or_default();
            start = end;
            line
        })
    }

    /// The bytes its lines cost against a queue's limit.
    #[must_use]
    pub fn cost(&self) -> usize {
        self.text.len() + self.ends.len() * LINE_COST
    }

    /// The bytes its buffers hold allocated, used or not.
    #[must_use]
    pub fn held(&self) -> usize {
        self.text.capacity() + self.ends.capacity() * LINE_COST
    }

    fn clear(&mut self) {
        self.text.clear();
        self.ends.clear();
    }

    /// Gives back what a burst grew, keeping [`INBOUND_KEEP`] bytes of text and as many line ends as the smallest
    /// lines would take.
    fn shrink(&mut self) {
        self.text.shrink_to(INBOUND_KEEP);
        self.ends.shrink_to(INBOUND_KEEP / LINE_COST);
    }
}

#[derive(Debug)]
struct State {
    /// The lines queued since the world last drained.
    pending: InboundBatch,
    /// Closed by the world, by a flood, or because either end was dropped.
    closed: bool,
}

#[derive(Debug)]
struct Shared {
    state: Mutex<State>,
    limit: usize,
    wake: Waker,
}

impl Shared {
    fn state(&self) -> MutexGuard<'_, State> {
        // Nothing panics while holding the lock (appending text aside, which leaves the state valid).
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn close(&self) {
        let mut state = self.state();
        state.closed = true;
        // Nothing reads the lines of a closed queue.
        state.pending = InboundBatch::new();
    }
}

/// The connection's end of a session's inbound queue: it appends the lines it reads.
#[derive(Debug)]
pub struct InboundSender {
    shared: Arc<Shared>,
}

/// The world's end of a session's inbound queue: it takes the lines queued so far, in one batch.
#[derive(Debug)]
pub struct InboundReceiver {
    shared: Arc<Shared>,
}

/// A queue holding at most `limit` bytes of lines ([`InboundBatch::cost`]); `wake` is woken each time it goes from
/// empty to non-empty.
#[must_use]
pub fn inbound_queue(limit: usize, wake: Waker) -> (InboundSender, InboundReceiver) {
    let shared = Arc::new(Shared {
        state: Mutex::new(State {
            pending: InboundBatch::new(),
            closed: false,
        }),
        limit,
        wake,
    });
    (
        InboundSender {
            shared: Arc::clone(&shared),
        },
        InboundReceiver { shared },
    )
}

impl InboundSender {
    /// Appends one line. Wakes the world when the queue was empty.
    ///
    /// # Errors
    /// [`InboundError::Flooded`] when the line would take the queue past its limit (the queue closes: the caller
    /// ends the connection); [`InboundError::Closed`] when the world closed it.
    pub fn push(&self, line: &str) -> Result<(), InboundError> {
        let limit = self.shared.limit;
        let mut state = self.shared.state();
        if state.closed {
            return Err(InboundError::Closed);
        }
        let pending = &mut state.pending;
        let cost = line.len().saturating_add(LINE_COST);
        let Some(end) = pending
            .text
            .len()
            .checked_add(line.len())
            .filter(|_| pending.cost().saturating_add(cost) <= limit)
            .and_then(|end| u32::try_from(end).ok())
        else {
            state.closed = true;
            state.pending = InboundBatch::new();
            return Err(InboundError::Flooded);
        };
        let was_empty = pending.is_empty();
        reserve_text(&mut pending.text, line.len(), limit);
        reserve_ends(&mut pending.ends, limit / LINE_COST);
        pending.text.push_str(line);
        pending.ends.push(end);
        drop(state);
        if was_empty {
            self.shared.wake.wake_by_ref();
        }
        Ok(())
    }
}

impl Drop for InboundSender {
    fn drop(&mut self) {
        self.shared.close();
    }
}

impl InboundReceiver {
    /// Swaps the lines queued so far into `batch`, whose old lines are dropped (its buffers are reused). The next
    /// line pushed wakes the world again. Once a burst is over (the batch taken is small), the buffer given back to the
    /// queue shrinks to [`INBOUND_KEEP`].
    pub fn drain(&self, batch: &mut InboundBatch) {
        batch.clear();
        let mut state = self.shared.state();
        std::mem::swap(&mut state.pending, batch);
        if batch.text.len() <= INBOUND_KEEP / 2 {
            state.pending.shrink();
        }
    }

    /// Closes the queue: lines queued are dropped and every later push is refused ([`InboundError::Closed`]), which
    /// ends the connection.
    pub fn close(&self) {
        self.shared.close();
    }

    /// Whether the queue is closed: by the world, by a flood, or because the connection's end was dropped.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.shared.state().closed
    }

    /// The bytes the queue's buffer holds allocated, used or not (the batch the world drains into is its own).
    #[must_use]
    pub fn held(&self) -> usize {
        self.shared.state().pending.held()
    }
}

impl Drop for InboundReceiver {
    fn drop(&mut self) {
        self.shared.close();
    }
}

/// Makes room in `text` for `extra` more bytes, which fit the limit: growing by doubling, as `String` does, but never
/// past `limit`, so the buffer's capacity stays within it.
fn reserve_text(text: &mut String, extra: usize, limit: usize) {
    let needed = text.len() + extra;
    if needed > text.capacity() {
        let target = text.capacity().saturating_mul(2).clamp(needed, limit.max(needed));
        text.reserve_exact(target - text.len());
    }
}

/// Makes room in `ends` for one more line end, never past `most` entries (the most lines the limit lets in).
fn reserve_ends(ends: &mut Vec<u32>, most: usize) {
    let needed = ends.len() + 1;
    if needed > ends.capacity() {
        let target = ends
            .capacity()
            .saturating_mul(2)
            .max(needed)
            .max(8)
            .min(most.max(needed));
        ends.reserve_exact(target - ends.len());
    }
}
