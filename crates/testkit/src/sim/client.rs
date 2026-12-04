//! A fake session: the client's side and the server's side of one channel connection, through the real codec.

use proto::channel::{ChannelDecoder, ClientEncoder, SessionKey};
use proto::{Codepage, FrameError};
use std::collections::VecDeque;
use world::OUTPUT_LIMIT;

/// The session key every fake session uses: any key works, the cipher only has to be the real one.
const KEY: u32 = 0x1234;

/// One client of the simulator. What it sends goes through the client's encoder (packet numbers, packing, the
/// session cipher) and the server's decoder, as on a real connection; what the world sends goes through the client's
/// decoder. A wrong byte on either path fails here as it would on the wire.
#[derive(Debug)]
pub(crate) struct FakeSession {
    codepage: Codepage,
    encoder: ClientEncoder,
    /// The server's side of what the client sends.
    server: ChannelDecoder,
    /// The client's side of what the server sends.
    client: ChannelDecoder,
    bytes: Vec<u8>,
    scratch: String,
    /// What it received and the test has not read yet.
    pub(crate) inbox: VecDeque<String>,
    pub(crate) closed: bool,
}

impl FakeSession {
    pub(crate) fn new(codepage: Codepage, first_number: u16) -> Self {
        let mut encoder = ClientEncoder::new(codepage, first_number);
        let mut server = ChannelDecoder::from_client(proto::channel::DEFAULT_LIMIT);
        if let Some(key) = SessionKey::new(KEY) {
            encoder.set_session_key(key);
            server.set_session_key(key);
        }
        Self {
            codepage,
            encoder,
            server,
            client: ChannelDecoder::from_server(OUTPUT_LIMIT + 1024),
            bytes: Vec::new(),
            scratch: String::new(),
            inbox: VecDeque::new(),
            closed: false,
        }
    }

    /// Sends `line` from the client, and gives it back as the server reads it (without its packet number); a
    /// keep-alive stays here, as the lobby keeps it from the world.
    pub(crate) fn client_to_server(&mut self, line: &str, read: &mut dyn FnMut(&str)) -> Result<(), FrameError> {
        self.bytes.clear();
        self.encoder.encode(line, &mut self.bytes);
        self.server.feed(&self.bytes)?;
        while let Some(packet) = self.server.next_packet()? {
            self.scratch.clear();
            self.codepage.decode_into(packet, &mut self.scratch);
            let text = self.scratch.split_once(' ').map_or("", |(_, text)| text);
            if !(net::ClientPacket { number: 0, text }).is_keepalive() {
                read(text);
            }
        }
        Ok(())
    }

    /// Appends `text` packed as the server sends it, in the client's codepage.
    pub(crate) fn encode_from_server(&self, text: &str, out: &mut Vec<u8>) {
        let mut encoded = Vec::with_capacity(text.len());
        self.codepage.encode_into(text, &mut encoded);
        proto::channel::encode_server_packet(&encoded, out);
    }

    /// Reads what the server sent, packet by packet, into the inbox; `seen` gets each packet first.
    pub(crate) fn receive(&mut self, bytes: &[u8], seen: &mut dyn FnMut(&str)) -> Result<(), FrameError> {
        self.client.feed(bytes)?;
        while let Some(packet) = self.client.next_packet()? {
            let mut text = String::new();
            self.codepage.decode_into(packet, &mut text);
            seen(&text);
            self.inbox.push_back(text);
        }
        Ok(())
    }
}
