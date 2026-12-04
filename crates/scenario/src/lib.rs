//! The Luau scenario runner (plan §10.2.4, `docs/spec/toolkit/scenarios.md`): one script, run in the simulator
//! (in process, virtual time, twice, against a golden transcript) or against a live dev server (the headless client
//! over TCP, the world's commands and the clock through MCP).
//!
//! - [`api`]: what scripts call, as one registration table, bound into the Luau VM.
//! - [`shapes`]: the packets a script reads by field name.
//! - [`backend`]: the world of each mode ([`backend::sim`], [`backend::live`]).
//! - [`fixture`]: accounts and characters in a known state (`scenarios/fixtures/*.toml`).
//! - [`runner`]: one script in a VM; the simulator's two runs and golden transcripts; a live run.
//! - [`scratch`]: a scratch dev server for the live rung.
//! - [`cancel`]: SIGINT and SIGTERM stop a run, its teardown included.
//! - [`docs`]: `scenarios/api.d.luau` and the API document, written from the table.
//!
//! `mlua` (the Luau VM, built from C++) is a dependency of this crate only (decision D24).

pub mod api;
pub mod backend;
pub mod cancel;
pub mod docs;
pub mod error;
pub mod fixture;
pub mod json;
pub mod runner;
pub mod scratch;
pub mod shapes;
