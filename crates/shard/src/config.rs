//! [`ShardConfig`]: which channels a shard owns, its seed and its tick, and how channels are placed on shards.

use ids::ChannelId;

/// What a shard is given when it starts.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShardConfig {
    /// Its number, from 0.
    pub index: u16,
    /// The channels it owns: every map instance of them lives on it (D18).
    pub channels: Vec<ChannelId>,
    /// The world's seed (`world.seed`, or the scenario's); the shard's generator is derived from it and its index.
    pub seed: u64,
    /// How often active map instances tick, in milliseconds, when a system has a tick handler.
    pub tick_ms: u32,
}

/// The default tick of active map instances, in milliseconds. Nothing ticks in Phase 2; monsters (Phase 4) set the
/// rate their AI needs.
pub const DEFAULT_TICK_MS: u32 = 100;

/// The channels of each of `shards` shards (at least one), channels dealt round-robin in the order given (D18).
#[must_use]
pub fn assign_channels(channels: &[ChannelId], shards: usize) -> Vec<Vec<ChannelId>> {
    let shards = shards.max(1);
    let mut assigned = vec![Vec::new(); shards];
    for (n, &channel) in channels.iter().enumerate() {
        if let Some(list) = assigned.get_mut(n % shards) {
            list.push(channel);
        }
    }
    assigned
}
