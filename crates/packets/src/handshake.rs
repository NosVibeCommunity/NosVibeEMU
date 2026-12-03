//! The channel handshake: the three lines a client sends after connecting to a channel, before any packet with a
//! header.
//!
//! Like every line the client sends on the channel, each starts with the client's packet number, which the
//! connection reads first; these types are what follows it. The first line is encrypted with the handshake rule and
//! carries the session key; the account and password lines are encrypted with that key.
//!
//! After a channel move the second line is [`CrossChannelLogin`] (`DAC`) instead, and there is no third.
//!
//! Source: reference server, channel session (the first packet, then two lines of which it keeps the first word
//! each, or one `DAC` line).

use ids::CharacterSlot;
use proto::Rest;
use proto::channel::SessionKey;
use proto_derive::Packet;

/// The first line: the session key the login server handed out in the server list.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
pub struct SessionLine {
    /// The key.
    pub key: SessionKey,
}

/// The second line: the account name.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
pub struct AccountLine<'a> {
    /// The account name.
    pub account: &'a str,
    /// Whatever follows the name; the reference server ignores it.
    pub extra: Option<Rest<'a>>,
}

/// The third line: the account's password in plain text, or [`LAUNCHER_PASSWORD`] from a client the launcher
/// started.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
pub struct PasswordLine<'a> {
    /// The password.
    pub password: &'a str,
    /// Whatever follows the password; the reference server ignores it.
    pub extra: Option<Rest<'a>>,
}

/// The password a client started by the launcher sends: the account was already authenticated by the login
/// server, and the reference server accepts this word in place of the password.
pub const LAUNCHER_PASSWORD: &str = "thisisgfmode";

/// `DAC`, the second line after a channel move, in place of the account and password lines: the client comes back
/// on the channel `mz` named, with the character in the slot `mz` gave it (`docs/spec/connection/sessions.md` §3.1).
///
/// A second line is this one when its first word is `DAC` and at least two more follow (reference server: channel
/// session, which then waits for no password line).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "DAC")]
pub struct CrossChannelLogin<'a> {
    /// The account name.
    pub account: &'a str,
    /// The slot `mz` gave the client.
    #[packet(as = u8)]
    pub slot: CharacterSlot,
    /// The client's region number from its command line (`gf <region>`), `0..=9`: the client clamps any other to
    /// `0` (game: its start-up code and its `DAC` sender). The reference server does not read it.
    pub region: Option<u8>,
}
