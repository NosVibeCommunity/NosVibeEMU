//! The bounded receive buffer behind the frame decoders.

use alloc::vec::Vec;

use crate::error::FrameError;

/// Initial receive buffer size: fits typical client packets without allocating the full frame limit per idle session.
const INITIAL_SIZE: usize = 512;

/// Bytes received and not yet cut into packets, at most `limit` of them.
///
/// The bytes of the current, unfinished packet live in `data[start..end]`. Room for the next read is made by moving
/// them to the front, so the allocation never grows past `limit`. The buffer starts at [`INITIAL_SIZE`] (capped at
/// `limit`), doubles on demand when full, and shrinks back once emptied.
#[derive(Debug)]
pub(crate) struct RecvBuffer {
    data: Vec<u8>,
    start: usize,
    end: usize,
    limit: usize,
}

impl RecvBuffer {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            data: Vec::new(),
            start: 0,
            end: 0,
            limit,
        }
    }

    pub(crate) const fn limit(&self) -> usize {
        self.limit
    }

    /// Bytes waiting to be framed, writable (the ciphers transform them in place).
    pub(crate) fn pending_mut(&mut self) -> &mut [u8] {
        self.data.get_mut(self.start..self.end).unwrap_or(&mut [])
    }

    /// Takes a finished packet out: its first `len` pending bytes, followed by `skip` bytes (its end mark) that are
    /// dropped. The bytes stay in place until the next [`RecvBuffer::spare`], so they are returned borrowed.
    pub(crate) fn take(&mut self, len: usize, skip: usize) -> &[u8] {
        let first = self.start;
        self.start = first.saturating_add(len).saturating_add(skip).min(self.end);
        self.data.get(first..first.saturating_add(len)).unwrap_or(&[])
    }

    /// Room for the next read: the pending bytes are moved to the front and the buffer grows on demand up to its
    /// limit. Empty only when the pending bytes already fill the limit.
    pub(crate) fn spare(&mut self) -> &mut [u8] {
        if self.start > 0 {
            if self.start == self.end {
                self.start = 0;
                self.end = 0;
            } else {
                self.data.copy_within(self.start..self.end, 0);
                self.end -= self.start;
                self.start = 0;
            }
        }
        let base = INITIAL_SIZE.min(self.limit);
        if self.end == 0 && self.data.capacity() > base {
            self.data.truncate(base);
            self.data.shrink_to(base);
        }
        if self.data.is_empty() && base > 0 {
            self.data.resize(base, 0);
        } else if self.end == self.data.len() && self.data.len() < self.limit {
            let next = self.data.len().saturating_mul(2).clamp(base, self.limit);
            self.data.resize(next, 0);
        }
        self.data.get_mut(self.end..).unwrap_or(&mut [])
    }

    /// Marks `n` bytes of [`RecvBuffer::spare`] as received.
    pub(crate) fn commit(&mut self, n: usize) {
        self.end = (self.end + n).min(self.data.len());
    }

    /// Copies `bytes` in; fails, keeping nothing of them, if they do not fit.
    pub(crate) fn extend(&mut self, bytes: &[u8]) -> Result<(), FrameError> {
        let _ = self.spare();
        let needed = self.end.saturating_add(bytes.len());
        if needed > self.limit {
            return Err(FrameError::TooLong { limit: self.limit });
        }
        if needed > self.data.len() {
            let next = self.data.len().saturating_mul(2).clamp(needed, self.limit);
            self.data.resize(next, 0);
        }
        let Some(target) = self.data.get_mut(self.end..needed) else {
            return Err(FrameError::TooLong { limit: self.limit });
        };
        target.copy_from_slice(bytes);
        self.commit(bytes.len());
        Ok(())
    }
}
