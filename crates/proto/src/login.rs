//! The login connection: its cipher and framing, in both directions.
//!
//! Every packet is one line of codepage text ending in `\n`, and every byte, the `\n` included, is encrypted on its
//! own, so the cipher works in place and needs no state:
//!
//! - client to server: `(b ^ 0xC3) + 0x0F`, so the end of a packet is `0xD8`;
//! - server to client: `b + 0x0F`, so the end of a packet is `0x19`.
//!
//! Source: reference server, login decrypter and encrypter; the client's login send path (client reverse
//! engineering notes in the reference repository) for the client's side.

use alloc::vec::Vec;

use crate::buffer::RecvBuffer;
use crate::error::FrameError;

/// The end of a packet, before encryption.
const END: u8 = b'\n';

/// The most bytes a login decoder buffers without a packet end, unless set otherwise. The client's send buffer holds
/// 8 KiB, so no real login packet is longer.
pub const DEFAULT_LIMIT: usize = 8192;

/// Encrypts one byte the client sends.
#[must_use]
pub const fn encrypt_client_byte(byte: u8) -> u8 {
    (byte ^ 0xC3).wrapping_add(0x0F)
}

/// Decrypts one byte the client sent.
#[must_use]
pub const fn decrypt_client_byte(byte: u8) -> u8 {
    byte.wrapping_sub(0x0F) ^ 0xC3
}

/// Encrypts one byte the server sends.
#[must_use]
pub const fn encrypt_server_byte(byte: u8) -> u8 {
    byte.wrapping_add(0x0F)
}

/// Decrypts one byte the server sent.
#[must_use]
pub const fn decrypt_server_byte(byte: u8) -> u8 {
    byte.wrapping_sub(0x0F)
}

/// Appends one encrypted server packet (codepage bytes, without the line end) to `out`.
pub fn encrypt_server_packet(packet: &[u8], out: &mut Vec<u8>) {
    out.reserve(packet.len() + 1);
    out.extend(packet.iter().map(|&b| encrypt_server_byte(b)));
    out.push(encrypt_server_byte(END));
}

/// Appends one encrypted client packet (codepage bytes, without the line end) to `out`.
pub fn encrypt_client_packet(packet: &[u8], out: &mut Vec<u8>) {
    out.reserve(packet.len() + 1);
    out.extend(packet.iter().map(|&b| encrypt_client_byte(b)));
    out.push(encrypt_client_byte(END));
}

/// Cuts a stream of encrypted login bytes into decrypted packets.
///
/// Read into [`LoginDecoder::read_buf`] (or [`LoginDecoder::feed`]), then call [`LoginDecoder::next_packet`] until
/// it returns `None`. Bytes are decrypted in place, once; nothing is allocated after the first read.
///
/// [`LoginDecoder::has_packet`] answers whether a packet is ready without taking it, for a read loop that returns
/// the packet it borrows (a loop that returns `next_packet`'s borrow on one path and reads on another does not
/// borrow-check).
#[derive(Debug)]
pub struct LoginDecoder {
    buffer: RecvBuffer,
    /// Pending bytes already decrypted, from the start of the pending bytes.
    decrypted: usize,
    /// Pending bytes already searched for a line end, from the start of the pending bytes.
    searched: usize,
    /// The length of a whole packet [`LoginDecoder::has_packet`] found and [`LoginDecoder::next_packet`] has not taken.
    ready: Option<usize>,
    decrypt: fn(u8) -> u8,
}

impl LoginDecoder {
    /// The server's decoder of what the client sends, buffering at most `limit` bytes of an unfinished packet.
    #[must_use]
    pub fn from_client(limit: usize) -> Self {
        Self::new(limit, decrypt_client_byte)
    }

    /// A client's decoder of what the server sends (the headless client).
    #[must_use]
    pub fn from_server(limit: usize) -> Self {
        Self::new(limit, decrypt_server_byte)
    }

    fn new(limit: usize, decrypt: fn(u8) -> u8) -> Self {
        Self {
            buffer: RecvBuffer::new(limit),
            decrypted: 0,
            searched: 0,
            ready: None,
            decrypt,
        }
    }

    /// Room to read received bytes into; report how many with [`LoginDecoder::filled`]. Empty when an unfinished
    /// packet fills the limit, which [`LoginDecoder::next_packet`] reports as an error.
    pub fn read_buf(&mut self) -> &mut [u8] {
        self.buffer.spare()
    }

    /// Marks `n` bytes of [`LoginDecoder::read_buf`] as received.
    pub fn filled(&mut self, n: usize) {
        self.buffer.commit(n);
    }

    /// Copies received bytes in. Take every packet out first: this fails when the bytes do not fit in the limit.
    pub fn feed(&mut self, bytes: &[u8]) -> Result<(), FrameError> {
        self.buffer.extend(bytes)
    }

    /// Whether a whole packet has arrived, which [`LoginDecoder::next_packet`] then returns. Does the same work
    /// `next_packet` would, once: calling both costs no more than `next_packet` alone.
    ///
    /// # Errors
    /// As [`LoginDecoder::next_packet`].
    pub fn has_packet(&mut self) -> Result<bool, FrameError> {
        if self.ready.is_none() {
            self.ready = self.find()?;
        }
        Ok(self.ready.is_some())
    }

    /// The next whole packet, decrypted, without its line end; `None` until one has fully arrived.
    ///
    /// # Errors
    /// [`FrameError::TooLong`] when the limit is full and holds no packet end.
    pub fn next_packet(&mut self) -> Result<Option<&[u8]>, FrameError> {
        let len = match self.ready.take() {
            Some(len) => len,
            None => match self.find()? {
                Some(len) => len,
                None => return Ok(None),
            },
        };
        self.decrypted -= len + 1;
        self.searched = 0;
        Ok(Some(self.buffer.take(len, 1)))
    }

    /// Decrypts what arrived and searches it for a line end: the length of the first whole packet, if any.
    fn find(&mut self) -> Result<Option<usize>, FrameError> {
        let decrypt = self.decrypt;
        let pending = self.buffer.pending_mut();
        if let Some(fresh) = pending.get_mut(self.decrypted..) {
            fresh.iter_mut().for_each(|b| *b = decrypt(*b));
        }
        self.decrypted = pending.len();
        let found = pending
            .get(self.searched..)
            .and_then(|unsearched| unsearched.iter().position(|&b| b == END));
        let Some(offset) = found else {
            self.searched = pending.len();
            return if pending.len() >= self.buffer.limit() {
                Err(FrameError::TooLong {
                    limit: self.buffer.limit(),
                })
            } else {
                Ok(None)
            };
        };
        Ok(Some(self.searched + offset))
    }
}
