//! The channel handshake: the three lines a client sends after connecting to a channel, before any packet with a
//! header.
//!
//! Like every line the client sends on the channel, each starts with the client's packet number, which the
//! connection reads first; these types are what follows it. The first line is encrypted with the handshake rule and
//! carries the session key; the account and password lines are encrypted with that key.
//!
//! Source: reference server, channel session (the first packet, then two lines of which it keeps the first word
//! each).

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
