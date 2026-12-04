//! Interface packets shared by every screen.

use proto::Rest;
use proto_derive::Packet;

/// `info`, server to client: a dialog with a message, closed with OK. The character screen answers every refused
/// creation or deletion with one.
///
/// Source: reference server, info packet.
#[derive(Packet, Clone, Copy, Debug, PartialEq, Eq)]
#[packet(header = "info")]
pub struct Info<'a> {
    /// The text shown, in the client's language.
    pub message: Rest<'a>,
}
