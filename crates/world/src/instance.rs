//! [`MapInstance`]: a running copy of a map, and its lifecycle.

use crate::player::PlayerKey;
use crate::population::Population;
use crate::slab::SlabKey;
use crate::time::GameTime;
use core::fmt;
use ids::{ChannelId, MapId};
use smallvec::SmallVec;

/// A map instance of a shard. Shard-local and never reused: a key kept after the instance was dropped misses.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct MapInstanceId(pub(crate) SlabKey);

impl MapInstanceId {
    /// The key of `slot`: for a table rebuilt from a recording, never to forge a key into a live table.
    #[must_use]
    pub const fn from_slab_key(slot: SlabKey) -> Self {
        Self(slot)
    }

    /// Its slot in the instances table (a recording's snapshot writes it down).
    #[must_use]
    pub const fn slab_key(self) -> SlabKey {
        self.0
    }
}

impl fmt::Display for MapInstanceId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "instance {}#{}", self.0.index(), self.0.generation())
    }
}

/// Where a map instance is in its life (`docs/spec/world/runtime.md`, "Map lifecycle"). A cold map has no instance at
/// all: its grid lives once in the content version.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Lifecycle {
    /// Players are on it.
    Active,
    /// Its last player left at `since`; it is dropped at the wind-down deadline unless a player arrives first.
    Warm {
        /// When the last player left.
        since: GameTime,
    },
}

/// How many players a map instance holds without a heap allocation: a quiet map costs no list on the heap.
pub const INLINE_PLAYERS: usize = 8;

/// A running copy of a map on one channel.
#[derive(Debug)]
pub struct MapInstance {
    map: MapId,
    channel: ChannelId,
    /// Whether this instance is the channel's base instance for `map`.
    is_base: bool,
    players: SmallVec<[PlayerKey; INLINE_PLAYERS]>,
    lifecycle: Lifecycle,
    /// Counts the times it went warm: a wind-down timer scheduled for an earlier one is stale.
    warm_epoch: u32,
    /// Its monsters, NPCs, ground items and mates, the respawns due and the spatial index (players included).
    pub(crate) population: Population,
}

impl MapInstance {
    pub(crate) fn new(map: MapId, channel: ChannelId, now: GameTime) -> Self {
        Self {
            map,
            channel,
            is_base: false,
            players: SmallVec::new(),
            lifecycle: Lifecycle::Warm { since: now },
            warm_epoch: 0,
            population: Population::default(),
        }
    }

    pub(crate) fn new_base(map: MapId, channel: ChannelId, now: GameTime) -> Self {
        let mut instance = Self::new(map, channel, now);
        instance.is_base = true;
        instance
    }

    /// Whether this is the base instance of its map on its channel.
    #[must_use]
    pub const fn is_base(&self) -> bool {
        self.is_base
    }

    /// The map it is an instance of.
    #[must_use]
    pub const fn map(&self) -> MapId {
        self.map
    }

    /// Its channel.
    #[must_use]
    pub const fn channel(&self) -> ChannelId {
        self.channel
    }

    /// Its players, in the order they arrived: the order of every broadcast.
    #[must_use]
    pub fn players(&self) -> &[PlayerKey] {
        &self.players
    }

    /// Where it is in its life.
    #[must_use]
    pub const fn lifecycle(&self) -> Lifecycle {
        self.lifecycle
    }

    /// Which time it went warm (see [`crate::World::wind_down`]).
    #[must_use]
    pub const fn warm_epoch(&self) -> u32 {
        self.warm_epoch
    }

    /// How many monsters stand on it.
    #[must_use]
    pub fn monster_count(&self) -> usize {
        self.population.monsters.len()
    }

    /// How many NPCs stand on it.
    #[must_use]
    pub fn npc_count(&self) -> usize {
        self.population.npcs.len()
    }

    /// How many mates stand on it.
    #[must_use]
    pub fn mate_count(&self) -> usize {
        self.population.mates.len()
    }

    /// How many items lie on its ground.
    #[must_use]
    pub fn ground_count(&self) -> usize {
        self.population.ground.len()
    }

    /// The respawns due, by due time then placement ([`crate::Respawn`]).
    #[must_use]
    pub fn respawns(&self) -> &[crate::Respawn] {
        self.population.respawns()
    }

    /// The client ID its next monster, NPC or ground item gets.
    #[must_use]
    pub const fn next_client_id(&self) -> u32 {
        self.population.next_client_id()
    }

    /// The bytes it holds on the heap: its player list once it outgrew [`INLINE_PLAYERS`], its entity tables and
    /// indexes.
    #[must_use]
    pub fn heap_bytes(&self) -> usize {
        let players = if self.players.spilled() {
            self.players.capacity() * size_of::<PlayerKey>()
        } else {
            0
        };
        players + self.population.heap_bytes()
    }

    pub(crate) fn add(&mut self, player: PlayerKey) -> bool {
        self.players.push(player);
        let woke = matches!(self.lifecycle, Lifecycle::Warm { .. });
        self.lifecycle = Lifecycle::Active;
        woke
    }

    /// Removes `player`, keeping the order of the others; whether the instance went warm.
    pub(crate) fn remove(&mut self, player: PlayerKey, now: GameTime) -> bool {
        if let Some(index) = self.players.iter().position(|&p| p == player) {
            self.players.remove(index);
        }
        if self.players.is_empty() && self.lifecycle == Lifecycle::Active {
            self.lifecycle = Lifecycle::Warm { since: now };
            self.warm_epoch = self.warm_epoch.wrapping_add(1);
            return true;
        }
        false
    }
}
