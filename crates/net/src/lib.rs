//! Networking: listeners, connections, output queues, rate limits and the shutdown signal. Runs on the small Tokio
//! runtime and holds no game logic, and no account logic either: the flows before the world are in `lobby`, the world
//! is reached by typed messages (decision 0004, `docs/spec/connection/sessions.md`).
//!
//! - [`Listener`] accepts on one port, admits connections per address ([`Admission`]: connections open at once and
//!   opened per second) and runs a handler per connection in a task of its own.
//! - [`LoginConnection`] and [`ChannelConnection`] read packets (framing, ciphers, codepages, the channel's packet
//!   numbers from `proto`) with a deadline, and queue packets for the client.
//! - [`Outbox`]: the bounded output queue of a connection, written by a task of its own; a peer that does not read is
//!   disconnected.
//! - [`RateLimiter`]: a token bucket per address, for connections here and login attempts in `lobby`.
//! - [`Shutdown`]: stops the listeners, ends every connection's read, and waits for the connections to finish.

mod connection;
mod listener;
mod outbox;
mod race;
mod rate;
mod shutdown;

pub use connection::{ChannelConnection, ClientPacket, ConnectionSettings, LoginConnection, RecvError, WhenFull};
pub use listener::{
    Admission, AdmissionTicket, ChannelHandler, HandlerFuture, Listener, ListenerContext, LoginHandler, Refusal,
};
pub use outbox::{Closed, OUTPUT_IDLE_RECLAIM, OUTPUT_KEEP, OUTPUT_WARM, Outbox, OutputEnd};
pub use rate::{MAX_TRACKED, RateLimit, RateLimiter};
pub use shutdown::{Shutdown, ShutdownSignal, TaskGuard};
