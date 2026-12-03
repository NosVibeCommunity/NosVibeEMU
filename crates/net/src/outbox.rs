//! The output queue of a connection and the task that writes it to the socket.
//!
//! Encoded packets are appended to one byte buffer, bounded in bytes; a writer task swaps it with its own buffer and
//! writes the whole batch at once. Both buffers keep their capacity, so a warm connection allocates nothing to send.
//! A peer that does not read fills the buffer to its limit and is disconnected (plan §6: slow readers are
//! disconnected), and a write that takes longer than the write timeout disconnects it too.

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

#[derive(Debug)]
struct Shared {
    state: Mutex<State>,
    /// Wakes the writer: bytes arrived or the queue is closing.
    work: Notify,
    /// Wakes whoever waits for the writer to end.
    ended: Notify,
    limit: usize,
}

#[derive(Debug)]
struct State {
    pending: Vec<u8>,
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
    /// A queue holding at most `limit` bytes not yet written.
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            shared: Arc::new(Shared {
                state: Mutex::new(State {
                    pending: Vec::new(),
                    status: Status::Open,
                }),
                work: Notify::new(),
                ended: Notify::new(),
                limit,
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Nothing panics while holding the lock (appending bytes aside, which leaves the state valid).
        self.shared.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// Appends bytes `write` produces (one or more encoded packets) to the queue.
    ///
    /// # Errors
    /// [`Closed`] when the queue is closed, or when the bytes overflow its limit, which closes it: the writer then ends
    /// and the connection is dropped.
    pub fn push_with(&self, write: impl FnOnce(&mut Vec<u8>)) -> Result<(), Closed> {
        let mut state = self.state();
        if state.status != Status::Open {
            return Err(Closed);
        }
        write(&mut state.pending);
        if state.pending.len() > self.shared.limit {
            state.status = Status::Aborting(OutputEnd::Overflow);
            drop(state);
            self.shared.work.notify_one();
            return Err(Closed);
        }
        drop(state);
        self.shared.work.notify_one();
        Ok(())
    }

    /// Appends already encoded bytes (a packet encoded once for many clients, for example).
    ///
    /// # Errors
    /// As [`Outbox::push_with`].
    pub fn push(&self, bytes: &[u8]) -> Result<(), Closed> {
        self.push_with(|pending| pending.extend_from_slice(bytes))
    }

    /// Closes the queue: what is queued is still sent, then the connection's sending side is shut down.
    pub fn close(&self) {
        let mut state = self.state();
        if state.status == Status::Open {
            state.status = Status::Closing;
        }
        drop(state);
        self.shared.work.notify_one();
    }

    /// Closes the queue at once: what is queued is dropped.
    pub fn abort(&self) {
        self.abort_with(OutputEnd::Dropped);
    }

    fn abort_with(&self, reason: OutputEnd) {
        let mut state = self.state();
        if matches!(state.status, Status::Open | Status::Closing) {
            state.status = Status::Aborting(reason);
        }
        drop(state);
        self.shared.work.notify_one();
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
        let reason = loop {
            let status = {
                let mut state = self.state();
                std::mem::swap(&mut state.pending, &mut batch);
                state.status
            };
            if let Status::Aborting(reason) = status {
                break reason;
            }
            if !batch.is_empty() {
                match tokio::time::timeout(write_timeout, socket.write_all(&batch)).await {
                    Ok(Ok(())) => batch.clear(),
                    Ok(Err(_)) => break OutputEnd::WriteFailed,
                    Err(_) => break OutputEnd::WriteTimeout,
                }
                continue;
            }
            match status {
                Status::Open => self.shared.work.notified().await,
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
            state.pending.clear();
        }
        self.shared.ended.notify_waiters();
    }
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
