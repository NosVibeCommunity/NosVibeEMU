//! The deterministic shard core (`docs/spec/world/runtime.md`): typed inbox messages, dispatch to the systems,
//! timers and ticks, the engine's sequences (entering the world, map joins and changes, saves, leaving), and fault
//! containment.
//!
//! A [`Shard`] owns one [`world::World`] and runs the systems of a [`game_api::Registry`] on it. It has no thread,
//! clock or I/O of its own: the host (`runtime`) and the simulator (`testkit::sim`) feed it [`Inbound`] messages with
//! the time, call its step functions, and carry out its [`Outbound`] messages. Given the same content, registry,
//! seed, messages and times, it produces the same bytes (`AGENTS.md` §1.6).

mod config;
mod dispatch;
mod message;
pub mod record;
mod reload;
mod sequence;
mod shard;

pub use config::{DEFAULT_TICK_MS, ShardConfig, assign_channels};
pub use message::{
    CharacterRecord, CommandCaller, CommandId, Commit, FaultReport, Inbound, JointId, JointPart, NoPackets, Outbound,
    PacketBatch, PacketQueues, SaveFailed, SavePart, SaveSnapshot, Saved,
};
pub use record::{RECORDING_LIMIT, RecordError, Recording};
pub use reload::{
    Impact, InstanceImpact, PinInfo, RECONCILE_BUDGET, ReconcileCount, ReconcileReport, ReconcileRun, ReconcileScope,
    Violation, engine_reconcilers,
};
pub use sequence::{DURABLE_RETRY_MS, SAVE_DELAYED};
pub use shard::{Shard, ShardStats};
