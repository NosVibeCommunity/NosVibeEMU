//! The output queue of a connection and the task that writes it to the socket.
//!
//! Encoded packets are appended to one byte buffer; a writer task swaps it with its own buffer and writes the whole
//! batch at once. Both buffers keep their capacity while the connection is busy, so a warm connection allocates
//! nothing to send. Between batches each buffer keeps up to [`OUTPUT_WARM`], so ordinary traffic reuses them; a
//! buffer a burst grew past it is given back as soon as the writer is idle, and after [`OUTPUT_IDLE_RECLAIM`] without
//! output both shrink to [`OUTPUT_KEEP`].
//!
//! The bound: the bytes queued plus the batch being written never exceed the limit, and neither buffer's capacity
//! exceeds it. A push says how many bytes it writes at most and is refused before writing when they would not fit.
//! A peer that does not read fills the queue to its limit and is disconnected (plan §6: slow readers are
//! disconnected), at once, even while the writer waits on the socket; a write that takes longer than the write
//! timeout disconnects it too.

use crate::race::{Either, race};
use std::net::SocketAddr;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use tokio::net::tcp::OwnedWriteHalf;
use tokio::sync::Notify;

/// A handle to a connection's output queue. Cheap to clone; every clone pushes to the same queue, so whoever holds one
/// (the session, later the world) can send to the client.
#[derive(Debug, Clone)]
pub struct Outbox {
    shared: Arc<Shared>,
}

/// The output queue is closed: the connection is closing or gone, and nothing more is sent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Closed;

impl std::fmt::Display for Closed {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("the connection's output is closed")
    }
}

impl std::error::Error for Closed {}

/// Why a connection's output ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OutputEnd {
    /// The connection closed it after sending everything queued.
    Finished,
    /// More was queued than the limit allows: the peer does not read fast enough.
    Overflow,
    /// Writing to the socket failed (the peer is gone).
    WriteFailed,
    /// Writing one batch took longer than the write timeout.
    WriteTimeout,
    /// The connection dropped it without sending what was queued.
    Dropped,
}

/// The capacity an idle queue keeps of each of its two buffers: enough for the packets of a quiet moment.
pub const OUTPUT_KEEP: usize = 1024;

/// The capacity each buffer keeps across the short gaps between batches of a busy connection (a combat step's
/// packets), so steady traffic allocates nothing; a buffer grown past it is given back at the first idle moment.
pub const OUTPUT_WARM: usize = 4 * 1024;

/// How long a queue stays without output before its buffers shrink from [`OUTPUT_WARM`] to [`OUTPUT_KEEP`].
pub const OUTPUT_IDLE_RECLAIM: Duration = Duration::from_secs(1);

#[derive(Debug)]
struct Shared {
    state: Mutex<State>,
    /// Wakes the writer: bytes arrived or the queue is closing.
    work: Notify,
    /// Wakes a writer waiting on the socket: the queue was aborted (an overflow, the connection dropped).
    aborted: Notify,
    /// Wakes whoever waits for the writer to end.
    ended: Notify,
    limit: usize,
    /// The client's address, for the wire log.
    peer: SocketAddr,
}

#[derive(Debug)]
struct State {
    pending: Vec<u8>,
    /// The bytes of the batch the writer is writing.
    in_flight: usize,
    /// The capacity of the writer's buffer.
    batch_capacity: usize,
    /// Whether the writer is awake or has already been notified, so further pushes skip `work.notify_one()`.
    notified: bool,
    status: Status,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Status {
    Open,
    /// Send what is queued, then end.
    Closing,
    /// Stop now; the writer ends without sending the rest.
    Aborting(OutputEnd),
    /// The writer has ended.
    Ended(OutputEnd),
}

impl Outbox {
    /// A queue holding at most `limit` bytes not yet written, for the client at `peer`.
    pub(crate) fn new(limit: usize, peer: SocketAddr) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    pending: Vec::new(),
                    in_flight: 0,
                    batch_capacity: 0,
                    notified: true,
                    status: Status::Open,
                }),
                work: Notify::new(),
                aborted: Notify::new(),
                ended: Notify::new(),
                limit,
                peer,
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Nothing panics while holding the lock (appending bytes aside, which leaves the state valid).
        self.shared.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Appends the bytes `write` produces (one or more encoded packets), at most `max_len` of them, to the queue.
    /// `write` runs only when `max_len` more bytes fit: the queue never allocates past its limit.
    ///
    /// Private to the crate: `write` gets the raw buffer, so only the encoders whose output length is bounded by
    /// `max_len` call it ([`Outbox::push`], [`Outbox::push_channel_packet`], the login cipher). A buffer grown past
    /// the limit anyway is dropped and the queue overflows, so the bound holds even then.
    ///
    /// # Errors
    /// [`Closed`] when the queue is closed, or when `max_len` more bytes would take the queue and the batch being
    /// written past the limit (or `write` wrote or reserved more than it said and did): that closes the queue, the
    /// writer ends at once and the connection is dropped.
    pub(crate) fn push_with(&self, max_len: usize, write: impl FnOnce(&mut Vec<u8>)) -> Result<(), Closed> {
        let mut state = self.state();
        if state.status != Status::Open {
            return Err(Closed);
        }
        let limit = self.shared.limit;
        let queued = state.pending.len() + state.in_flight;
        if queued.saturating_add(max_len) > limit {
            drop(state);
            self.abort_with(OutputEnd::Overflow);
            return Err(Closed);
        }
        reserve(&mut state.pending, max_len, limit);
        write(&mut state.pending);
        if state.pending.len() + state.in_flight > limit || state.pending.capacity() > limit {
            state.pending = Vec::new();
            drop(state);
            self.abort_with(OutputEnd::Overflow);
            return Err(Closed);
        }
        let wake = !state.notified;
        state.notified = true;
        drop(state);
        if wake {
            self.shared.work.notify_one();
        }
        Ok(())
    }

    /// Appends already encoded bytes (a packet encoded once for many clients, for example).
    ///
    /// # Errors
    /// [`Closed`] when the queue is closed, or when the bytes would take the queue and the batch being written past
    /// the limit: that closes the queue, the writer ends at once and the connection is dropped.
    pub fn push(&self, bytes: &[u8]) -> Result<(), Closed> {
        tracing::trace!(target: "wire", peer = %self.shared.peer, bytes = bytes.len(), "send (encoded)");
        self.push_with(bytes.len(), |pending| pending.extend_from_slice(bytes))
    }

    /// Appends one channel packet, its text in the client's codepage, packed as the server sends it
    /// ([`proto::channel::encode_server_packet`]).
    ///
    /// # Errors
    /// As [`Outbox::push`].
    pub fn push_channel_packet(&self, text: &[u8]) -> Result<(), Closed> {
        // Server lines carry no secret on a channel. The text is built only when the wire log is on.
        tracing::trace!(target: "wire", peer = %self.shared.peer, text = %String::from_utf8_lossy(text), "send");
        self.push_with(channel_packet_len(text.len()), |pending| {
            proto::channel::encode_server_packet(text, pending);
        })
    }

    /// The bytes queued and being written: what counts against the limit.
    #[must_use]
    pub fn queued(&self) -> usize {
        let state = self.state();
        state.pending.len() + state.in_flight
    }

    /// The bytes the queue's two buffers hold allocated, used or not.
    #[must_use]
    pub fn held(&self) -> usize {
        let state = self.state();
        state.pending.capacity() + state.batch_capacity
    }

    /// Closes the queue: what is queued is still sent, then the connection's sending side is shut down.
    pub fn close(&self) {
        let mut state = self.state();
        if state.status == Status::Open {
            state.status = Status::Closing;
        }
        let wake = !state.notified;
        state.notified = true;
        drop(state);
        if wake {
            self.shared.work.notify_one();
        }
    }

    /// Closes the queue at once: what is queued is dropped.
    pub fn abort(&self) {
        self.abort_with(OutputEnd::Dropped);
    }

    fn abort_with(&self, reason: OutputEnd) {
        let mut state = self.state();
        if matches!(state.status, Status::Open | Status::Closing) {
            if matches!(reason, OutputEnd::Overflow) {
                // The one close the server makes on its own besides the timeouts: say so, once per connection.
                tracing::warn!(peer = %self.shared.peer, limit = self.shared.limit, queued = state.pending.len() + state.in_flight,
                    "output queue overflow: the client does not read fast enough; disconnecting");
            }
            state.status = Status::Aborting(reason);
        }
        let wake = !state.notified;
        state.notified = true;
        drop(state);
        if wake {
            self.shared.work.notify_one();
        }
        // A writer waiting on the socket registered before it read the status, so it hears this.
        self.shared.aborted.notify_waiters();
    }

    /// Why the queue ended, once it was aborted (an overflow, the connection dropped) or its writer ended; `None` while
    /// it is open or closing. The connection checks it before each packet it reads, so a connection whose output ended
    /// stops at once, even with packets still buffered or ready on the socket.
    pub(crate) fn end(&self) -> Option<OutputEnd> {
        match self.state().status {
            Status::Open | Status::Closing => None,
            Status::Aborting(reason) | Status::Ended(reason) => Some(reason),
        }
    }

    /// Whether the queue still takes packets.
    #[must_use]
    pub fn is_open(&self) -> bool {
        self.state().status == Status::Open
    }

    /// Resolves once the writer has ended, with why.
    pub async fn ended(&self) -> OutputEnd {
        loop {
            let notified = self.shared.ended.notified();
            let mut notified = std::pin::pin!(notified);
            notified.as_mut().enable();
            if let Status::Ended(reason) = self.state().status {
                return reason;
            }
            notified.await;
        }
    }

    /// Writes the queue to `socket` until it is closed or the connection fails. Run as the connection's writer task.
    pub(crate) async fn write_to(self, mut socket: OwnedWriteHalf, write_timeout: Duration) {
        let mut batch = Vec::new();
        // Whether the last idle wait lasted `OUTPUT_IDLE_RECLAIM` without output: the buffers shrink to the idle size.
        let mut sustained = false;
        let reason = loop {
            // Registered before the status is read, so an abort from here on wakes the write below.
            let aborted = self.shared.aborted.notified();
            let mut aborted = std::pin::pin!(aborted);
            aborted.as_mut().enable();
            let status = {
                let mut state = self.state();
                std::mem::swap(&mut state.pending, &mut batch);
                state.in_flight = batch.len();
                state.batch_capacity = batch.capacity();
                state.status
            };
            if let Status::Aborting(reason) = status {
                break reason;
            }
            if !batch.is_empty() {
                let write = tokio::time::timeout(write_timeout, socket.write_all(&batch));
                match race(write, aborted).await {
                    Either::Left(Ok(Ok(()))) => {
                        batch.clear();
                        self.state().in_flight = 0;
                        sustained = false;
                    }
                    Either::Left(Ok(Err(_))) => break OutputEnd::WriteFailed,
                    Either::Left(Err(_)) => break OutputEnd::WriteTimeout,
                    // Only an abort wakes it; the half-written batch is dropped with the connection.
                    Either::Right(()) => match self.state().status {
                        Status::Aborting(reason) => break reason,
                        _ => break OutputEnd::Dropped,
                    },
                }
                continue;
            }
            match status {
                Status::Open => {
                    // Idle: give back what a burst grew (past the warm size, or past the idle size once idle for
                    // long), outside the mutex so producers never block on deallocation.
                    let keep = if sustained { OUTPUT_KEEP } else { OUTPUT_WARM };
                    shrink(&mut batch, keep);
                    // Registered before `notified` is cleared under the lock, so no push from then on is missed.
                    let work = self.shared.work.notified();
                    let mut work = std::pin::pin!(work);
                    work.as_mut().enable();
                    let mut oversized = Vec::new();
                    let (wait, reclaim) = {
                        let mut state = self.state();
                        // Only an empty buffer is swapped out: queued bytes are never lost.
                        if state.pending.is_empty() && state.pending.capacity() > keep {
                            std::mem::swap(&mut state.pending, &mut oversized);
                        }
                        state.batch_capacity = batch.capacity();
                        let idle = state.pending.is_empty() && state.status == Status::Open;
                        if idle {
                            state.notified = false;
                        }
                        let reclaim = state.pending.capacity() > OUTPUT_KEEP || batch.capacity() > OUTPUT_KEEP;
                        (idle, reclaim)
                    };
                    drop(oversized);
                    if wait {
                        if reclaim {
                            // A timed-out wait drops `work`; a notification it had taken passes to the next waiter
                            // (or stays as a permit), and the loop rereads the state before waiting again.
                            sustained = tokio::time::timeout(OUTPUT_IDLE_RECLAIM, work).await.is_err();
                        } else {
                            work.await;
                        }
                    }
                }
                _ => {
                    // Closing with nothing left: tell the peer we are done.
                    let _ = tokio::time::timeout(write_timeout, socket.shutdown()).await;
                    break OutputEnd::Finished;
                }
            }
        };
        {
            let mut state = self.state();
            state.status = Status::Ended(reason);
            state.pending = Vec::new();
            state.in_flight = 0;
            state.batch_capacity = 0;
        }
        self.shared.ended.notify_waiters();
    }
}

/// Makes room in `pending` for `extra` more bytes, which fit the limit: growing by doubling, as `Vec` does, but never
/// past the limit, so the buffer's capacity stays within it.
fn reserve(pending: &mut Vec<u8>, extra: usize, limit: usize) {
    let needed = pending.len() + extra;
    if needed > pending.capacity() {
        let target = pending.capacity().saturating_mul(2).clamp(needed, limit.max(needed));
        pending.reserve_exact(target - pending.len());
    }
}

/// Shrinks an empty buffer grown past `keep`.
fn shrink(buffer: &mut Vec<u8>, keep: usize) {
    if buffer.capacity() > keep {
        buffer.shrink_to(keep);
    }
}

/// The bytes a channel packet of `text_len` text bytes takes packed: one header per chunk of at most
/// [`MAX_CHUNK`](proto::channel::pack::MAX_CHUNK) bytes, and the end byte (`proto::channel::pack::pack_server`).
pub(crate) const fn channel_packet_len(text_len: usize) -> usize {
    text_len + text_len.div_ceil(proto::channel::pack::MAX_CHUNK) + 1
}

/// The writer of a dropped connection ends without sending: a connection always ends its queue, so the writer task
/// never outlives it.
#[derive(Debug)]
pub(crate) struct AbortOnDrop(pub(crate) Outbox);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort_with(OutputEnd::Dropped);
    }
}
