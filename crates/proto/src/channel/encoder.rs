//! Writing channel packets.

use alloc::vec::Vec;

use super::cipher::{SessionKey, Stage};
use super::pack;
use crate::codepage::Codepage;
use crate::writer;

/// Appends one server packet, given as codepage text, to `out`, as the channel sends it.
///
/// The server's side has no key, so a packet encoded once can be sent to every client of the same codepage.
pub fn encode_server_packet(text: &[u8], out: &mut Vec<u8>) {
    pack::pack_server(text, out);
}

/// What a client sends on the channel: its packet numbers, its packing and its cipher. Used by the headless client.
///
/// Every packet is written as `"<number> <text>"`, where the number counts up from the client's random start and
/// wraps from 65535 to 0. The first packet (the session key line) is encrypted with the handshake rule; call
/// [`ClientEncoder::set_session_key`] after it.
#[derive(Debug)]
pub struct ClientEncoder {
    codepage: Codepage,
    stage: Stage,
    next_number: u16,
    scratch: Vec<u8>,
}

impl ClientEncoder {
    /// An encoder whose first packet gets `first_number` (the client draws it at random).
    #[must_use]
    pub const fn new(codepage: Codepage, first_number: u16) -> Self {
        Self {
            codepage,
            stage: Stage::Handshake,
            next_number: first_number,
            scratch: Vec::new(),
        }
    }

    /// Encrypts every later packet with `key`.
    pub const fn set_session_key(&mut self, key: SessionKey) {
        self.stage = Stage::keyed(key);
    }

    /// The number the next packet will carry.
    #[must_use]
    pub const fn next_number(&self) -> u16 {
        if self.next_number == u16::MAX {
            0
        } else {
            self.next_number
        }
    }

    /// Appends `text` as the client's next packet to `out`, and returns the packet number it carries.
    pub fn encode(&mut self, text: &str, out: &mut Vec<u8>) -> u16 {
        // The client turns 65535 into 0 before it writes the number, then counts on from there.
        let number = self.next_number();
        self.next_number = number.wrapping_add(1);

        self.scratch.clear();
        let mut digits = [0_u8; 20];
        self.scratch
            .extend_from_slice(writer::decimal(u64::from(number), &mut digits));
        self.scratch.push(b' ');
        self.codepage.encode_into(text, &mut self.scratch);

        let start = out.len();
        pack::pack_client(&self.scratch, out);
        let stage = self.stage;
        if let Some(packed) = out.get_mut(start..) {
            packed.iter_mut().for_each(|b| *b = stage.encrypt(*b));
        }
        number
    }
}
