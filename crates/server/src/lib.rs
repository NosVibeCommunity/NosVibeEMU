//! The server: composes every crate into one process. The only crate that lists every system.
//!
//! Phase 1 runs the lobby (`lobby`) on PostgreSQL (`persistence`) with a stub world. The binary is in `main.rs`; the
//! library holds the configuration and the commands so the tests can reach them.

pub mod commands;
pub mod config;
pub mod world;
