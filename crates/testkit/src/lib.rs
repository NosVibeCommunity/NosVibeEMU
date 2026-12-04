//! Testing tools: the deterministic simulator and the headless client. The Luau scenario runner built on them is the
//! `scenario` crate, which keeps the Luau VM out of every crate that only needs these.
//!
//! - [`client`]: the game client's login and channel sides over TCP; the `headless` binary runs it against a live
//!   server (`docs/spec/connection/sessions.md`, "Live check").
//! - [`harness`]: a lobby on loopback ports with a recording world, or with the real world's runtime.
//! - [`sim`]: the deterministic simulator: every shard on one thread, a virtual clock, fake sessions through the real
//!   codec, transcripts and the run-twice check (`docs/spec/world/runtime.md`, "Simulator").

pub mod client;
pub mod harness;
pub mod sim;
