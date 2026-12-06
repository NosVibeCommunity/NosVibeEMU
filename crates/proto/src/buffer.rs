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
            self.grow_to(base);
        } else if self.end == self.data.len() && self.data.len() < self.limit {
            self.grow_to(self.data.len().saturating_mul(2).clamp(base, self.limit));
        }
        self.data.get_mut(self.end..).unwrap_or(&mut [])
    }

    /// Grows the buffer to `len` bytes (at most the limit), reserving exactly that much: `resize` alone may round the
    /// capacity up past the limit.
    fn grow_to(&mut self, len: usize) {
        let len = len.min(self.limit);
        self.data.reserve_exact(len.saturating_sub(self.data.len()));
        self.data.resize(len, 0);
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
            self.grow_to(self.data.len().saturating_mul(2).clamp(needed, self.limit));
        }
        let Some(target) = self.data.get_mut(self.end..needed) else {
            return Err(FrameError::TooLong { limit: self.limit });
        };
        target.copy_from_slice(bytes);
        self.commit(bytes.len());
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::{INITIAL_SIZE, RecvBuffer};
    use crate::error::FrameError;
    use alloc::vec::Vec;

    /// Fills the spare room completely; how many bytes that was.
    fn fill(buffer: &mut RecvBuffer, byte: u8) -> usize {
        let room = buffer.spare();
        room.fill(byte);
        let n = room.len();
        buffer.commit(n);
        n
    }

    #[test]
    fn it_starts_small_doubles_when_full_and_stops_at_the_limit() {
        let mut buffer = RecvBuffer::new(4096);
        assert_eq!(buffer.spare().len(), INITIAL_SIZE);
        let mut sizes = Vec::new();
        loop {
            let n = fill(&mut buffer, 0x41);
            if n == 0 {
                break;
            }
            sizes.push(buffer.end);
        }
        assert_eq!(sizes, [512, 1024, 2048, 4096]);
        assert_eq!(buffer.data.len(), 4096);
        assert!(buffer.spare().is_empty(), "full at the limit");
        assert_eq!(buffer.pending_mut().len(), 4096);
    }

    #[test]
    fn a_limit_below_the_initial_size_is_the_whole_buffer() {
        let mut buffer = RecvBuffer::new(100);
        assert_eq!(fill(&mut buffer, 1), 100);
        assert!(buffer.spare().is_empty());
        assert_eq!(buffer.data.capacity(), 100);
    }

    #[test]
    fn it_shrinks_back_once_drained_and_keeps_an_unfinished_packet() {
        let mut buffer = RecvBuffer::new(8192);
        while fill(&mut buffer, 7) > 0 {}
        assert_eq!(buffer.data.len(), 8192);
        // Everything but the last 10 bytes is taken: those move to the front, the buffer keeps its size.
        assert_eq!(buffer.take(8182, 0).len(), 8182);
        assert_eq!(buffer.spare().len(), 8192 - 10);
        assert_eq!(buffer.pending_mut(), [7; 10]);
        // Drained: the next read finds the initial size again.
        assert_eq!(buffer.take(9, 1).len(), 9);
        assert_eq!(buffer.spare().len(), INITIAL_SIZE);
        assert_eq!(buffer.data.capacity(), INITIAL_SIZE);
    }

    /// A limit that is not the initial size doubled: the last growth is short of a doubling, and the capacity must
    /// still stop at the limit (an amortised `resize` would double it past).
    #[test]
    fn a_fragmented_frame_of_exactly_the_limit_never_allocates_past_it() {
        const LIMIT: usize = 5000;
        let mut buffer = RecvBuffer::new(LIMIT);
        let mut received = 0;
        while received < LIMIT {
            let room = buffer.spare();
            let n = room.len().min(300);
            room[..n].fill(9);
            buffer.commit(n);
            received += n;
            assert!(
                buffer.data.capacity() <= LIMIT,
                "capacity {} at {received}",
                buffer.data.capacity()
            );
        }
        assert_eq!(buffer.pending_mut().len(), LIMIT);
        assert!(buffer.spare().is_empty());
        assert!(buffer.data.capacity() <= LIMIT);

        let mut extended = RecvBuffer::new(LIMIT);
        for _ in 0..LIMIT / 250 {
            extended.extend(&[4; 250]).unwrap();
            assert!(
                extended.data.capacity() <= LIMIT,
                "capacity {}",
                extended.data.capacity()
            );
        }
        assert_eq!(extended.pending_mut().len(), LIMIT);
    }

    #[test]
    fn extend_grows_to_exactly_the_limit_and_refuses_past_it() {
        let mut buffer = RecvBuffer::new(4096);
        buffer.extend(&[1; 600]).unwrap();
        assert_eq!(buffer.pending_mut().len(), 600);
        buffer.extend(&[2; 3496]).unwrap();
        assert_eq!(buffer.pending_mut().len(), 4096);
        assert!(buffer.data.capacity() <= 4096);
        assert_eq!(buffer.extend(&[3]), Err(FrameError::TooLong { limit: 4096 }));
        assert_eq!(buffer.pending_mut().len(), 4096, "nothing of a refused extend is kept");
        let mut fresh = RecvBuffer::new(4096);
        assert_eq!(fresh.extend(&[0; 4097]), Err(FrameError::TooLong { limit: 4096 }));
        assert!(fresh.pending_mut().is_empty());
    }
}
