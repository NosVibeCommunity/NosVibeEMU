//! The server: composes every crate into one process. The systems come through `game` (decision D17 in
//! `docs/plan/phase-2.md`).
//!
//! `server run` loads the content, starts the world (`runtime`, with `game`'s systems), the lobby on PostgreSQL
//! (`persistence`) handing characters to the world, and stops them in order. The binary is in `main.rs`; the library
//! holds the configuration and the commands so the tests can reach them.

pub mod admin;
pub mod commands;
pub mod config;
pub mod logs;
