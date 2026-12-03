//! Every packet of the game protocol, one module per domain, declared with `#[derive(Packet)]`.
//!
//! The same definitions are shared by the server, the headless client and the replay tools. Each packet's wire
//! header is in its `#[packet(header = ...)]` attribute and in `docs/spec/connection/packets.md`, which also gives
//! the direction, field order and meaning of each. Game codes that the database stores too (class, gender, hair) are
//! `ids` types, sent as their number.

pub mod character_screen;
pub mod handshake;
pub mod login;
pub mod ui;
