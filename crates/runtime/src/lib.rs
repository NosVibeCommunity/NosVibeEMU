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
mod family_convert;
pub mod fixture;
mod host;
mod hub;
mod item_ids;
mod joins;
mod mail;
mod metrics;
mod realm_host;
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
    ClockMode, ContentConfig, ContentWaits, DEFAULT_INBOX_LIMIT, DEFAULT_RECORDINGS, DayConfig, RuntimeConfig,
    SavePolicy, default_shards,
};
pub use content::{DEFAULT_LOG, DEFAULT_WATCH_MS};
pub use convert::audit_data;

/// The content commands' answers, built from the same values a world without a host holds: the scenario runner's
/// simulator answers `content.*` with them, so a script reads one shape in both modes
/// (`docs/spec/toolkit/scenarios.md` §2, `docs/spec/content/reload.md` §6).
pub mod content_answers {
    pub use crate::content::commands::{
        APPLY_USAGE, CONTENT_BUSY, ContentCall, OVERLAY_USAGE, PLAN_USAGE, ROLLBACK_USAGE, content_specs,
    };
    pub use crate::content::log::{KEPT, origin_name, problems_json};
    pub use crate::content::report::{diff, files, impact, part_key, pin, places, readers, reconciled};
    pub use crate::content::service::hex;
    pub use crate::content::source::{apply_overlay, overlay_changes, overlay_paths};
}
pub use host::{PlayerView, ShardView, answer_packets, channel_move_packets, command_line};
pub use joins::JOIN_END;
pub use realm_host::{bazaar_keys_touched, bazaar_reindex};
pub use runtime::{ContentReader, RECORDING_BUDGET, Runtime, RuntimeError, SessionsReader, Stopped};
