//! Packing: how channel packet text is laid out in bytes, in both directions, before the client's cipher.
//!
//! A packed packet is a sequence of chunks ended by [`END`]. A chunk starts with a header byte:
//!
//! - bit 7 clear: a **literal** chunk of `header` bytes, each the bitwise complement of a text byte;
//! - bit 7 set: a **nibble** chunk of `header & 0x7F` characters from [`NIBBLE_CHARS`], two per byte, high nibble
//!   first; nibbles `0` and `0xF` stand for nothing (the padding of an odd count is `0`).
//!
//! A chunk holds at most [`MAX_CHUNK`] characters. The server sends literal chunks only; the client packs runs of
//! digits, spaces, `-` and `.` into nibble chunks.
//!
//! Sources: reference server, channel encrypter (literal chunks of up to 126 bytes, the end byte) and decrypter (the
//! nibble table); client reverse engineering notes (chunk sizes and which characters the client packs).

use alloc::vec::Vec;

use super::cipher::Stage;

/// The end of a packed packet.
pub const END: u8 = 0xFF;

/// The most characters one chunk holds.
pub const MAX_CHUNK: usize = 0x7E;

/// The characters of nibbles `1..=14`; nibbles `0` and `15` stand for nothing.
pub const NIBBLE_CHARS: [u8; 14] = *b" -.0123456789\n";

/// Bit 7 of a chunk header: set for a nibble chunk.
const NIBBLE_FLAG: u8 = 0x80;

/// The number of bytes after a chunk header that belong to its chunk.
#[must_use]
pub const fn chunk_body_len(header: u8) -> usize {
    let count = (header & !NIBBLE_FLAG) as usize;
    if header & NIBBLE_FLAG == 0 {
        count
    } else {
        count.div_ceil(2)
    }
}

/// The nibble of a character the client packs, or `None` for one it writes literally.
const fn client_nibble(byte: u8) -> Option<u8> {
    match byte {
        b' ' => Some(1),
        b'-' => Some(2),
        b'.' => Some(3),
        b'0'..=b'9' => Some(byte - b'0' + 4),
        _ => None,
    }
}

/// Appends the packed form of `text` as the server sends it: literal chunks, then [`END`].
pub fn pack_server(text: &[u8], out: &mut Vec<u8>) {
    out.reserve(text.len() + text.len().div_ceil(MAX_CHUNK) + 1);
    for chunk in text.chunks(MAX_CHUNK) {
        push_literal(chunk, out);
    }
    out.push(END);
}

/// Appends the packed form of `text` as the client sends it: runs of packable characters in nibble chunks, the rest
/// in literal chunks, then [`END`].
pub fn pack_client(text: &[u8], out: &mut Vec<u8>) {
    let mut rest = text;
    while let Some(&first) = rest.first() {
        let packable = client_nibble(first).is_some();
        let run = rest
            .iter()
            .position(|&b| client_nibble(b).is_some() != packable)
            .unwrap_or(rest.len());
        let (run_bytes, tail) = rest.split_at(run);
        for chunk in run_bytes.chunks(MAX_CHUNK) {
            if packable {
                push_nibbles(chunk, out);
            } else {
                push_literal(chunk, out);
            }
        }
        rest = tail;
    }
    out.push(END);
}

/// A literal chunk; `chunk` holds at most [`MAX_CHUNK`] bytes.
fn push_literal(chunk: &[u8], out: &mut Vec<u8>) {
    // At most `MAX_CHUNK` (126) bytes, so the length fits in the header's seven bits.
    out.push(chunk.len() as u8);
    let start = out.len();
    out.extend_from_slice(chunk);
    for byte in &mut out[start..] {
        *byte = !*byte;
    }
}

/// A nibble chunk; `chunk` holds at most [`MAX_CHUNK`] packable characters.
fn push_nibbles(chunk: &[u8], out: &mut Vec<u8>) {
    // At most `MAX_CHUNK` (126) characters, so the count fits in the header's seven bits.
    out.push(NIBBLE_FLAG | chunk.len() as u8);
    for pair in chunk.chunks(2) {
        let nibble = |i: usize| pair.get(i).and_then(|&b| client_nibble(b)).unwrap_or(0);
        out.push(nibble(0) << 4 | nibble(1));
    }
}

/// Appends the text of one packed packet, its chunks without the [`END`] byte, to `out`.
///
/// Never fails: a chunk cut short by the end of `packed` yields what it holds. The frame decoders only hand it whole
/// chunks.
pub fn unpack(packed: &[u8], out: &mut Vec<u8>) {
    let mut rest = packed;
    while let Some((&header, body)) = rest.split_first() {
        let len = chunk_body_len(header).min(body.len());
        let (chunk, tail) = body.split_at(len);
        if header & NIBBLE_FLAG == 0 {
            out.extend(chunk.iter().map(|&b| !b));
        } else {
            let count = usize::from(header & !NIBBLE_FLAG);
            let nibbles = chunk.iter().flat_map(|&b| [b >> 4, b & 0x0F]).take(count);
            out.extend(
                nibbles.filter_map(|n| usize::from(n).checked_sub(1).and_then(|i| NIBBLE_CHARS.get(i)).copied()),
            );
        }
        rest = tail;
    }
}

/// Where the packet starting at `packed[0]` ends.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Scan {
    /// The [`END`] byte is at this index.
    Complete(usize),
    /// More bytes are needed; scanning resumes at this chunk header.
    Incomplete(usize),
}

/// Walks the chunk headers of `packed` from `from` (0, or a header an earlier call stopped at) to the [`END`] byte.
///
/// Bytes from `*decrypted` on are decrypted in place with `stage` as the walk reaches them, and `*decrypted` moves
/// past them: no byte is decrypted twice, and none after the end byte, whose key may still change.
pub(crate) fn scan(packed: &mut [u8], from: usize, decrypted: &mut usize, stage: Stage) -> Scan {
    let mut prepare = |packed: &mut [u8], upto: usize| -> bool {
        if upto > packed.len() {
            return false;
        }
        if let Some(fresh) = packed.get_mut(*decrypted..upto) {
            fresh.iter_mut().for_each(|b| *b = stage.decrypt(*b));
            *decrypted = upto;
        }
        true
    };
    let mut at = from;
    loop {
        if !prepare(packed, at + 1) {
            return Scan::Incomplete(at);
        }
        let Some(&header) = packed.get(at) else {
            return Scan::Incomplete(at);
        };
        if header == END {
            return Scan::Complete(at);
        }
        let body_end = at + 1 + chunk_body_len(header);
        if !prepare(packed, body_end) {
            return Scan::Incomplete(at);
        }
        at = body_end;
    }
}
