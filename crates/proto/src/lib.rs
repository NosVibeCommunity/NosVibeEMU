//! The wire protocol: framing, the ciphers, codepages and the packet traits that `#[derive(Packet)]` implements.
//!
//! - [`login`] and [`channel`]: the two connection kinds, each with its cipher and framing in both directions (the
//!   server's side, and the client's side for the headless client). Decoders work in place in a bounded buffer and
//!   allocate nothing once warm.
//! - [`Codepage`]: the client's text encodings.
//! - [`Reader`], [`Writer`], [`Field`], [`Fields`], [`Packet`]: reading packet text without copying, and writing it
//!   into a reusable buffer.
//!
//! `no_std` with `alloc`, so it stays portable and free of runtime dependencies. The protocol is described in
//! `docs/spec/connection/protocol.md`.

#![no_std]

extern crate alloc;

mod buffer;
pub mod channel;
mod codepage;
mod error;
pub mod field;
pub mod login;
mod packet;
mod reader;
mod writer;

pub use codepage::{Codepage, Region};
pub use error::{DecodeError, DecodeErrorKind, FrameError};
pub use field::{Blank, Field, Nullable, Rest};
pub use packet::{Fields, Packet, decode_line, encode_into};
pub use reader::Reader;
pub use writer::Writer;
