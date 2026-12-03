//! Cutting a channel stream into packets.

use alloc::vec::Vec;

use super::cipher::{SessionKey, Stage};
use super::pack::{self, Scan};
use crate::buffer::RecvBuffer;
use crate::error::FrameError;

/// Cuts a stream of channel bytes into packets of codepage text.
///
/// Read into [`ChannelDecoder::read_buf`] (or [`ChannelDecoder::feed`]), then call [`ChannelDecoder::next_packet`]
/// until it returns `None`. Bytes are decrypted in place as a packet is found, and never past its end, so the session
/// key can be set between two packets of one read. The text is unpacked into a buffer the decoder keeps: nothing is
/// allocated once both buffers have grown to the largest packet.
#[derive(Debug)]
pub struct ChannelDecoder {
    buffer: RecvBuffer,
    stage: Stage,
    /// Pending bytes already decrypted, from the start of the pending bytes.
    decrypted: usize,
    /// The chunk header the scan of the current packet resumes at.
    resume: usize,
    text: Vec<u8>,
}

impl ChannelDecoder {
    /// The server's decoder of what a client sends, buffering at most `limit` bytes of an unfinished packet. It reads
    /// the first packet with the handshake rule until [`ChannelDecoder::set_session_key`] is called.
    #[must_use]
    pub fn from_client(limit: usize) -> Self {
        Self::new(limit, Stage::Handshake)
    }

    /// A client's decoder of what the server sends (the headless client).
    #[must_use]
    pub fn from_server(limit: usize) -> Self {
        Self::new(limit, Stage::Plain)
    }

    fn new(limit: usize, stage: Stage) -> Self {
        Self {
            buffer: RecvBuffer::new(limit),
            stage,
            decrypted: 0,
            resume: 0,
            text: Vec::new(),
        }
    }

    /// Decrypts every packet after the current one with `key`. Call it once the first packet, which carries the
    /// key, has been read.
    pub const fn set_session_key(&mut self, key: SessionKey) {
        self.stage = Stage::keyed(key);
    }

    /// Room to read received bytes into; report how many with [`ChannelDecoder::filled`]. Empty when an unfinished
    /// packet fills the limit, which [`ChannelDecoder::next_packet`] reports as an error.
    pub fn read_buf(&mut self) -> &mut [u8] {
        self.buffer.spare()
    }

    /// Marks `n` bytes of [`ChannelDecoder::read_buf`] as received.
    pub fn filled(&mut self, n: usize) {
        self.buffer.commit(n);
    }

    /// Copies received bytes in. Take every packet out first: this fails when the bytes do not fit in the limit.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<(), FrameError> {
        self.buffer.extend(bytes)
    }

    /// The text of the next whole packet, still in its codepage; `None` until one has fully arrived.
    ///
    /// The client's packets start with its packet number; the server's do not.
    pub fn next_packet(&mut self) -> Result<Option<&[u8]>, FrameError> {
        let pending = self.buffer.pending_mut();
        match pack::scan(pending, self.resume, &mut self.decrypted, self.stage) {
            Scan::Incomplete(at) => {
                self.resume = at;
                if pending.len() >= self.buffer.limit() {
                    Err(FrameError::TooLong {
                        limit: self.buffer.limit(),
                    })
                } else {
                    Ok(None)
                }
            }
            Scan::Complete(end) => {
                self.decrypted = 0;
                self.resume = 0;
                self.text.clear();
                pack::unpack(self.buffer.take(end, 1), &mut self.text);
                Ok(Some(&self.text))
            }
        }
    }
}
