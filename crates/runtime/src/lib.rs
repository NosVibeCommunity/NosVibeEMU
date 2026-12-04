//! The world's host (`docs/spec/world/saves.md`): one OS thread per shard running the deterministic core (`shard`) on
//! the real or a manual clock, the lobby's [`lobby::WorldGate`] into it, per-session inbound queues, the flush of each
//! step's output to the connections' queues (`net::Outbox`), the write-behind save worker, and the stop in order.
//!
//! [`Runtime::start`] starts it; [`Runtime::gate`] is what the lobby hands characters to; [`Runtime::shutdown`] stops
//! it after the lobby and before the database. Game code never runs here: the shards run the systems of the
//! registry they are given (`game::registry` in the server).

mod capture;
mod clock;
mod commands;
mod config;
mod content;
mod convert;
mod host;
mod hub;
mod joins;
mod metrics;
mod record;
mod runtime;
pub mod saves;
#[cfg(test)]
mod shutdown_tests;

pub use clock::Clock;
pub use commands::{
    CLOCK_BUSY, CLOCK_RUNS, HostReads, MAX_ADVANCE_MS, UNSETTLED, WORLD_COMMANDS, register_world_commands,
};
pub use config::{
    ClockMode, ContentConfig, DEFAULT_INBOX_LIMIT, DEFAULT_RECORDINGS, RuntimeConfig, SavePolicy, default_shards,
};
pub use content::{DEFAULT_LOG, DEFAULT_WATCH_MS};
pub use host::{PlayerView, ShardView, answer_packets, channel_move_packets, command_line};
pub use joins::JOIN_END;
pub use runtime::{ContentReader, RECORDING_BUDGET, Runtime, RuntimeError, SessionsReader, Stopped};
