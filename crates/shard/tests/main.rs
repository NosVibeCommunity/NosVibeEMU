//! The tests of `shard`: one binary (AGENTS.md §5). Every test runs real engine code on a small content set and a
//! probe system that speaks stand-in packets (`support`).

mod commands;
mod commit;
mod determinism;
mod durable;
mod entry;
mod faults;
mod items;
mod maps;
mod realm;
mod reconcile;
mod record;
mod saves;
mod support;
mod timers;
