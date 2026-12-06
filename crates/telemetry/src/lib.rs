//! Low-level telemetry (plan §5, §11; `docs/spec/toolkit/budgets.md`): what the process costs and how long the shards
//! take, measured without disturbing what is measured.
//!
//! - [`CountingAllocator`]: the system allocator with counters: allocations and bytes per thread (for "no allocation
//!   on this path" checks) and per [`ThreadRole`] (shard threads, network threads, the rest). Opt-in: a binary or a
//!   test binary installs it with `#[global_allocator]`; nothing else in this crate touches allocation, so a binary
//!   that does not install it pays nothing.
//! - [`Histogram`]: durations in fixed log-linear buckets, recorded without allocation; percentiles, merge.
//! - [`resident_bytes`]: the process's resident set size, from `/proc`.
//! - [`trim_heap`]: gives the allocator's free pages back to the system after a bulk load.
//!
//! The only crate besides `proto` where `unsafe` is allowed (`AGENTS.md` §1.5). The `unsafe` is confined to two
//! places: [`alloc`]'s four forwarding functions (a global allocator is an `unsafe` trait), and [`trim_heap`]'s one
//! FFI call to glibc's `malloc_trim`, compiled on `linux` with the `gnu` environment only (a no-op on Windows and
//! musl).

mod alloc;
mod histogram;
mod process;

pub use alloc::{
    AllocSnapshot, CountingAllocator, RoleCounters, ThreadCounters, ThreadRole, installed, set_thread_role, snapshot,
    thread_counters, thread_role,
};
pub use histogram::{BUCKETS, Histogram, Percentiles};
pub use process::{resident_bytes, trim_heap, vm_rss_bytes};
