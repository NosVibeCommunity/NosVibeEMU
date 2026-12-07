//! [`Request`]: what a system asks the engine to do after its handler returns.

use content::CellPos;
use ids::{ChannelId, MapId};
use realm::{RealmOpId, RealmRequest, RealmWrite};
use world::{MapInstanceId, PlayerKey};

/// Something only the engine does, because it runs a sequence other systems take part in (`docs/spec/world/runtime.md`,
/// "Sequences"). Requests run in the order they were made, after the handler that made them.
#[derive(Clone, Debug, PartialEq, Eq)]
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
    /// Moves a player to its own map again, on the instance it stands on: off the map (`LeftMap`), onto it again (map
    /// join slots, `JoinedMap`), then a save. The client loads the map again, so it draws what the map's current
    /// content says (a reload changed the map's grid or the client map it is drawn as). It lands on its cell when that
    /// is still walkable, else on the nearest walkable cell at most `world::LANDING_RADIUS` steps away, else on a
    /// random position of the map (`world::landing_cell`); a map that is gone or has no walkable cell sends it to the
    /// safe place instead (a map change there). A player that stands nowhere is counted as stale.
    RejoinMap {
        /// The player.
        player: PlayerKey,
    },
    /// Draws a map instance's entities again: `mapclear` to the instance, then, for each of its players, every map join
    /// slot that draws entities ([`crate::MapJoinSlot::is_entity`]: the portals' `gp`s; later monsters, NPCs and
    /// drops). Nobody changes map. An instance that is gone is counted as stale.
    RefreshEntities {
        /// The instance.
        instance: MapInstanceId,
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
    /// Sends a request to the realm (D154): the host carries it to the realm's inbox in the order made.
    Realm(RealmRequest),
    /// Saves two players of the shard in one transaction (D156: a trade): a snapshot of each, sent as one joint save.
    /// Their held answers are released when it is stored; until then, the host writes every later save of either as a
    /// joint of both.
    SaveJoint {
        /// The two players.
        players: [PlayerKey; 2],
    },
    /// Saves a player with the realm rows of an operation the realm reserved, in one transaction (D156): the save is
    /// answered to the shard and to the realm, which then makes the operation final (or keeps it while the save is sent
    /// again).
    SaveWith {
        /// The player.
        player: PlayerKey,
        /// The operation the realm reserved ([`realm::RealmAnswer::Reserved`]).
        op: RealmOpId,
        /// What it writes.
        write: RealmWrite,
    },
    /// Tells the realm's directory what changed of a player (its options, mute, family; the engine reports levels and
    /// maps itself).
    SyncPresence {
        /// The player.
        player: PlayerKey,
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
