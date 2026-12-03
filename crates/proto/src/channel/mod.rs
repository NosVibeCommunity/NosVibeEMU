//! The channel connection: its cipher, packing and framing, in both directions.
//!
//! A packet is codepage text, **packed** into chunks and ended by `0xFF` (see [`pack`]). What the server sends is
//! only packed. What the client sends starts with the client's packet number (`"<number> <packet>"`), is packed,
//! and then every byte is encrypted on its own: with a fixed rule for the first packet, which carries the session
//! key, and with that key for every later packet (see [`SessionKey`]).
//!
//! Sources: reference server, channel encrypter and decrypter; client reverse engineering notes in the reference
//! repository (the client's send path) for the client's side. The full description is in
//! `docs/spec/connection/protocol.md`.

mod cipher;
mod decoder;
mod encoder;
pub mod pack;

pub use cipher::SessionKey;
pub use decoder::ChannelDecoder;
pub use encoder::{ClientEncoder, encode_server_packet};

/// The most bytes a channel decoder buffers without a packet end, unless set otherwise. The client never sends a
/// packet longer than its 8 KiB send buffer.
pub const DEFAULT_LIMIT: usize = 8192;
