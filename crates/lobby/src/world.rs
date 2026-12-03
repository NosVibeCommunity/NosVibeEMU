//! The hand-over to the world: the only way the lobby reaches it (plan §3: typed messages).
//!
//! When the client answers `OK` with `game_start`, the lobby sends a [`WorldEntry`] through the server's
//! [`WorldGate`]; when the connection of a session in the world ends, a [`WorldExit`]. Phase 2's world consumes them;
//! until then the server's stub logs and acknowledges them.

use ids::{AccountId, ChannelId, CharacterId};
use net::Outbox;
use persistence::{Character, Role};
use proto::Region;
use std::fmt;

/// A character entering the world on a channel.
#[derive(Debug, Clone)]
pub struct WorldEntry {
    /// The account playing it.
    pub account: AccountId,
    /// What the account may do.
    pub role: Role,
    /// The character, as stored when it was selected.
    pub character: Character,
    /// The channel.
    pub channel: ChannelId,
    /// The client's region (its language and codepage).
    pub region: Region,
    /// The client's output queue: the world sends to the client through it, each packet's text in the region's
    /// codepage (`Outbox::push_channel_packet`), or bytes it packed once for many clients (`Outbox::push`).
    pub outbox: Outbox,
}

/// A character leaving the world: its connection ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldExit {
    /// The account.
    pub account: AccountId,
    /// The character.
    pub character: CharacterId,
    /// The channel.
    pub channel: ChannelId,
}

/// The world did not take a character in (it is shutting down, or its inbox is gone).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WorldRefused;

impl fmt::Display for WorldRefused {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("the world refused the character")
    }
}

impl std::error::Error for WorldRefused {}

/// The world's inbox, as the lobby sees it. Delivering must not block: the world runs on its own threads and the
/// implementation queues the message.
pub trait WorldGate: Send + Sync {
    /// Hands a character over. On `Err` the connection is closed and the session ends.
    ///
    /// # Errors
    /// [`WorldRefused`] when the world does not take it.
    fn enter(&self, entry: WorldEntry) -> Result<(), WorldRefused>;

    /// Tells the world a character's connection ended.
    fn leave(&self, exit: WorldExit);
}
