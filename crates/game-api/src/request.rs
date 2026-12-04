//! [`Request`]: what a system asks the engine to do after its handler returns.

use content::CellPos;
use ids::{ChannelId, MapId};
use world::PlayerKey;

/// Something only the engine does, because it runs a sequence other systems take part in (`docs/spec/world/runtime.md`,
/// "Sequences"). Requests run in the order they were made, after the handler that made them.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Request {
    /// Moves a player to a map: off its map (`LeftMap`), onto the target (map join slots, `JoinedMap`), then a save.
    ChangeMap {
        /// The player.
        player: PlayerKey,
        /// The map, on the player's channel.
        map: MapId,
        /// The cell; a random walkable cell of the map when `None`.
        cell: Option<CellPos>,
    },
    /// Saves a player now, if anything saved changed.
    Save {
        /// The player.
        player: PlayerKey,
    },
    /// Ends a player's connection; it leaves the world when the connection's end comes back as an exit.
    Disconnect {
        /// The player.
        player: PlayerKey,
        /// Why.
        reason: DisconnectReason,
    },
    /// Moves a player to another channel: a save, then the host sends it there once the save is durable (D22).
    MoveChannel {
        /// The player.
        player: PlayerKey,
        /// The channel.
        channel: ChannelId,
    },
}

/// Why the world ends a connection.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum DisconnectReason {
    /// The character is already in the world, or the session is.
    Duplicate,
    /// The session's channel is not one of this shard's.
    WrongShard,
    /// The step produced more output for the session than it may hold.
    OutputOverflow,
    /// The player's map instance failed twice in a row while it was being moved to safety.
    Fault,
    /// The shard stops.
    Shutdown,
    /// A game master or an operator ended it.
    Kicked,
}
