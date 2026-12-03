//! Moving to another channel: where to reconnect (`mz`) and how the client shows the move (`it`). On the target
//! channel the client then logs in with [`crate::handshake::CrossChannelLogin`] (`DAC`).
//!
//! Sources: reference server, channel change event (it sends `mz`, then `it`, then closes the connection), the `mz`
//! and `it` packets; the client's `mz`, `it` and reconnect code for what it keeps.

use ids::CharacterSlot;
use proto_derive::Packet;

/// `mz`, server to client: reconnect to this channel with the character in this slot. The server closes the
/// connection after `it`; the client connects to the address and sends `DAC` in place of its account and password.
///
/// The client keeps the port as a signed 16-bit number and connects with it sign-extended (game: its `mz` handler
/// stores the number in 16 bits, its reconnect reads it back with a signed load), so a channel this packet names
/// listens on a port up to `32767`.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "mz")]
pub struct ChannelMove<'a> {
    /// The channel's IPv4 address.
    pub address: &'a str,
    /// The channel's port, at most `32767`.
    pub port: u16,
    /// The slot of the character to enter with; the client sends it back in `DAC`.
    #[packet(as = u8)]
    pub slot: CharacterSlot,
}

/// `it`, server to client: how the client presents the channel move that follows. The client keeps the number with
/// the `mz` address (game: its `it` handler; a field that is not a number counts as [`Travel::ToAct4`]).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "it")]
pub struct ChannelTravel {
    /// The kind of move.
    pub mode: Travel,
}

/// The kind of a channel move, by the client's code.
///
/// Source: reference server, `it` mode enum. Its own channel change command sends [`Travel::ToPortAlveus`] for any
/// move between ordinary channels; which mode suits that move best is an open question
/// (`docs/spec/world/packets.md`).
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Travel {
    /// `1`: by ship to Act 4.
    ShipToAct4 = 1,
    /// `2`: to Act 4.
    ToAct4 = 2,
    /// `3`: to Port Alveus.
    ToPortAlveus = 3,
}
