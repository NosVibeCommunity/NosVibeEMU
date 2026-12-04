//! The measurements as commands (`docs/spec/toolkit/budgets.md`): `metrics` (each shard thread's step times and
//! counters), `metrics.reset`, and `memory` (the allocator's counters per thread role, the resident size, the
//! content's grids, each shard's world estimators). Their state is the host's: the step histograms live on the shard
//! threads, the allocator's counters in the process.

use super::host::{host, on_every_shard, spec};
use crate::host::ShardHost;
use crate::runtime::Shared;
use control::{Availability, CommandsBuilder};
use game_api::{Access, CommandError, Role};
use serde_json::{Value, json};
use std::sync::Arc;
use telemetry::Percentiles;

/// Adds `metrics`, `metrics.reset` and `memory`.
pub(crate) fn register_metrics(shared: &Arc<Shared>, commands: &mut CommandsBuilder) {
    host(
        commands,
        shared,
        spec(
            "metrics",
            &[],
            "Each shard thread since its start or the last metrics.reset: step times (count, p50, p90, p99, p99.9, \
             max, mean, in nanoseconds), inbox messages and the busiest step, the shard's counters since its start \
             (packets, unknown and refused packets, stale requests, faults, timers), all as of the end of the last \
             completed step; its players, map instances and pending timers now.",
            &[],
            Access {
                role: Role::GameMaster,
                changes_state: false,
            },
            Availability::Always,
        ),
        metrics,
    );
    host(
        commands,
        shared,
        spec(
            "metrics.reset",
            &[],
            "Starts the step times and message counts of every shard thread again from now (a measurement after a \
             warm-up).",
            &[],
            Access {
                role: Role::Administrator,
                changes_state: true,
            },
            Availability::Always,
        ),
        metrics_reset,
    );
    host(
        commands,
        shared,
        spec(
            "memory",
            &[],
            "What the process holds: its resident size, the counting allocator's bytes per thread role (shard, \
             network, other; when the binary installs it), the content's grid bytes, and each shard's world: its \
             estimated heap bytes, players, map instances, the largest player and instance.",
            &[],
            Access {
                role: Role::GameMaster,
                changes_state: false,
            },
            Availability::Always,
        ),
        memory,
    );
}

fn percentiles_json(p: Percentiles) -> Value {
    json!({
        "count": p.count,
        "min_ns": p.min,
        "p50_ns": p.p50,
        "p90_ns": p.p90,
        "p99_ns": p.p99,
        "p999_ns": p.p999,
        "max_ns": p.max,
        "mean_ns": p.mean,
    })
}

impl ShardHost {
    /// The step times and the shard's counters as of the same boundary, the end of the last completed step (this
    /// command runs inside a step); players, instances and timers as they are now.
    fn metrics_json(&self) -> Value {
        let stats = self.metrics.completed;
        let world = self.shard.world();
        json!({
            "shard": self.index,
            "channels": self.shard.config().channels.iter().map(|c| c.get()).collect::<Vec<_>>(),
            "since_ms": u64::try_from(self.metrics.since.elapsed().as_millis()).unwrap_or(u64::MAX),
            "steps": percentiles_json(self.metrics.steps.percentiles()),
            "messages": self.metrics.messages,
            "busiest_step": self.metrics.busiest,
            "packets": stats.packets,
            "unknown_packets": stats.unknown_packets,
            "refused_packets": stats.refused_packets,
            "stale_requests": stats.stale_requests,
            "faults": stats.faults,
            "timers_fired": stats.timers,
            "players": world.player_count(),
            "instances": world.instance_count(),
            "pending_timers": self.shard.pending_timers(),
        })
    }

    fn memory_json(&self) -> Value {
        let world = self.shard.world();
        let largest_player = world.players().filter_map(|(key, _)| world.player_bytes(key)).max();
        let largest_instance = world.instances().filter_map(|(id, _)| world.instance_bytes(id)).max();
        json!({
            "shard": self.index,
            "world_heap_bytes": world.heap_bytes(),
            "players": world.player_count(),
            "instances": world.instance_count(),
            "largest_player_bytes": largest_player,
            "largest_instance_bytes": largest_instance,
        })
    }
}

async fn metrics(shared: Arc<Shared>, _: String) -> Result<Value, CommandError> {
    let shards = on_every_shard(&shared, |host| host.metrics_json()).await?;
    Ok(json!({ "shards": shards }))
}

async fn metrics_reset(shared: Arc<Shared>, _: String) -> Result<Value, CommandError> {
    let shards = on_every_shard(&shared, |host| host.metrics.reset()).await?;
    Ok(json!({ "reset": shards.len() }))
}

async fn memory(shared: Arc<Shared>, _: String) -> Result<Value, CommandError> {
    let shards = on_every_shard(&shared, |host| host.memory_json()).await?;
    let allocations = telemetry::snapshot();
    let content = shared.content();
    let roles: Vec<Value> = allocations
        .roles
        .iter()
        .map(|role| {
            json!({
                "role": role.role.name(),
                "allocations": role.counters.allocations,
                "allocated_bytes": role.counters.allocated_bytes,
                "frees": role.counters.frees,
                "freed_bytes": role.counters.freed_bytes,
                "live_bytes": role.live_bytes(),
            })
        })
        .collect();
    Ok(json!({
        "resident_bytes": telemetry::resident_bytes(),
        "allocator": {
            "installed": telemetry::installed(),
            "live_bytes": allocations.live_bytes(),
            "allocations": allocations.total().allocations,
            "roles": roles,
        },
        "content": {
            "version": content.version().get(),
            "maps": content.maps().len(),
            "grid_bytes": content.grid_bytes(),
        },
        "shards": shards,
    }))
}
