//! The bounded receive buffer behind the frame decoders.

use alloc::vec::Vec;

use crate::error::FrameError;

/// Bytes received and not yet cut into packets, at most `limit` of them.
///
/// The bytes of the current, unfinished packet live in `data[start..end]`. Room for the next read is made by moving
/// them to the front, so the allocation never grows past `limit`.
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

    /// Room for the next read: the pending bytes are moved to the front and the buffer is grown up to its limit.
    /// Empty only when the pending bytes already fill the limit.
    pub(crate) fn spare(&mut self) -> &mut [u8] {
        if self.start > 0 {
            self.data.copy_within(self.start..self.end, 0);
            self.end -= self.start;
            self.start = 0;
        }
        if self.data.len() < self.limit {
            self.data.resize(self.limit, 0);
        }
        self.data.get_mut(self.end..).unwrap_or(&mut [])
    }

    /// Marks `n` bytes of [`RecvBuffer::spare`] as received.
    pub(crate) fn commit(&mut self, n: usize) {
        self.end = (self.end + n).min(self.data.len());
    }

    /// Copies `bytes` in; fails, keeping nothing of them, if they do not fit.
    pub(crate) fn extend(&mut self, bytes: &[u8]) -> Result<(), FrameError> {
        let spare = self.spare();
        let Some(target) = spare.get_mut(..bytes.len()) else {
            return Err(FrameError::TooLong { limit: self.limit });
        };
        target.copy_from_slice(bytes);
        self.commit(bytes.len());
        Ok(())
    }
}
