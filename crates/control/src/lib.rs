//! Operations: the admin command registry and its front ends (`docs/spec/toolkit/commands.md`, plan §10.2.1).
//!
//! - [`Commands`]: every command, from the shards' registry (the systems' commands, `game_api`) and from the host
//!   (`runtime`, `server`: their state lives outside the shards).
//! - [`Control`]: one call, whatever the front end: lookup, role and mode, arguments ([`args`]), the run on the
//!   shards through [`Dispatch`] (which `runtime` implements) or on the host, the answers joined.
//! - Front ends: MCP over HTTP on a loopback address ([`mcp`], [`http`]), its client ([`client`], used by
//!   `server control`), and the in-game `$` line ([`game`]), whose answers read in each command's chat form
//!   ([`chat`]); `help`, built in ([`help`]).

pub mod args;
pub mod chat;
pub mod client;
mod command;
mod dispatch;
pub mod game;
pub mod help;
pub mod http;
pub mod mcp;
mod service;

pub use command::{
    Availability, Caller, Command, Commands, CommandsBuilder, CommandsError, HostCall, HostFuture, HostHandler,
    HostSpec, Mode, PlayerCaller, Run, tool_name,
};
pub use dispatch::{Dispatch, DispatchError, JoinError, ShardAnswer, ShardAnswers, join};
pub use service::{CallError, Control, GameAnswer};
