//! Testing tools: the deterministic simulator, the headless client, the scenario runner and packet replay.
//!
//! - [`client`]: the game client's login and channel sides over TCP; the `headless` binary runs it against a live
//!   server (`docs/spec/connection/sessions.md`, "Live check").
//! - [`harness`]: a lobby on loopback ports with a recording world, or with the real world's runtime.
//! - [`sim`]: the deterministic simulator: every shard on one thread, a virtual clock, fake sessions through the real
//!   codec, transcripts and the run-twice check (`docs/spec/world/runtime.md`, "Simulator").
//! - [`replay`]: a recording of a server's shard replayed and checked (`docs/spec/toolkit/recorder.md`).

pub mod client;
pub mod harness;
pub mod replay;
pub mod sim;
