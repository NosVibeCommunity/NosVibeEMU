//! The wire protocol: framing, the ciphers, codepages and the packet traits that `#[derive(Packet)]`
//! implements.
//!
//! `no_std` with `alloc`, so it stays portable and free of runtime dependencies.

#![no_std]

extern crate alloc;
