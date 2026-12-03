//! Testing tools: the deterministic simulator, the headless client, the scenario runner and packet replay.
//!
//! Phase 1 holds the [`client`] (the game client's login and channel sides over TCP) and the [`harness`] (a lobby on
//! loopback ports with a recording world). The `headless` binary runs the client against a live server
//! (`docs/spec/connection/sessions.md`, "Live check").

pub mod client;
pub mod harness;
