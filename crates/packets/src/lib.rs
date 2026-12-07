//! Every packet of the game protocol, one module per domain, declared with `#[derive(Packet)]`.
//!
//! The same definitions are shared by the server, the headless client and the replay tools. Each packet's wire
//! header is in its `#[packet(header = ...)]` attribute and in the packet specs, which also give the direction,
//! field order and meaning of each: `docs/spec/connection/packets.md` for sign-in and the character screen,
//! `docs/spec/world/packets.md` for the world. Game codes that the database stores too (class, gender, hair) are
//! `ids` types, sent as their number.

pub mod bazaar;
pub mod buffs;
pub mod channel;
pub mod character_screen;
pub mod chat;
pub mod combat;
pub mod companions;
pub mod entity;
pub mod families;
pub mod friends;
pub mod groups;
pub mod handshake;
pub mod items;
pub mod login;
pub mod mail;
pub mod monsters;
pub mod movement;
pub mod npcs;
pub mod rewards;
pub mod shops;
pub mod specialists;
pub mod trade;
pub mod ui;
pub mod upgrades;
pub mod world;

/// Whether a client line with this header may carry a secret (a password) after the handshake: a log shows only its
/// header and length. The handshake's own lines (session key, account, password) are never shown. A command line
/// (`$<command> ...`, [`chat::CommandLine`]) is one: its arguments may hold anything (a fixture's password), so only the
/// command's name is shown.
#[must_use]
pub fn carries_secret(header: &str) -> bool {
    use proto::Packet as _;
    header == character_screen::DeleteCharacter::HEADER || chat::CommandLine::is_command(header)
}
