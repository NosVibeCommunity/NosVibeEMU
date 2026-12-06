//! Testing tools: the deterministic simulator and the headless client. The Luau scenario runner built on them is the
//! `scenario` crate, which keeps the Luau VM out of every crate that only needs these.
//!
//! - [`budgets`]: the budgets of plan §11, the shard step harness that measures them (`docs/spec/toolkit/budgets.md`).
//! - [`client`]: the game client's login and channel sides over TCP; the `headless` binary runs it against a live
//!   server (`docs/spec/connection/sessions.md`, "Live check").
//! - [`fight`]: the pure parts of the fight swarm (the `swarm` binary, `docs/spec/toolkit/swarm.md`).
//! - [`harness`]: a lobby on loopback ports with a recording world, or with the real world's runtime.
//! - [`sim`]: the deterministic simulator: every shard on one thread, a virtual clock, fake sessions through the real
//!   codec, transcripts and the run-twice check (`docs/spec/world/runtime.md`, "Simulator").
//! - [`swarm`]: N headless bots on a live server, for latency and memory (`docs/spec/toolkit/budgets.md`).
//! - [`replay`]: a recording of a server's shard replayed and checked (`docs/spec/toolkit/recorder.md`).
//! - [`probe`]: the probe of live reload: every part changed, every reader and reconciler checked
//!   (`docs/spec/content/reload.md` §7).
//! - [`server`]: the `server` binary's command, isolated from the caller's `NOSVIBE_*` variables.

pub mod budgets;
pub mod client;
pub mod fight;
pub mod harness;
pub mod probe;
pub mod replay;
pub mod server;
pub mod sim;
pub mod swarm;
