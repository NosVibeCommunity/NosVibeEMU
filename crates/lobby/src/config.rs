//! What the lobby is told by the server's configuration.

use crate::texts::Texts;
use ids::ChannelId;
use net::{ConnectionSettings, RateLimit};
use persistence::StartingValues;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

/// Everything the lobby needs to run. [`LobbyConfig::new`] gives the defaults of `docs/spec/connection/sessions.md`.
#[derive(Debug, Clone)]
pub struct LobbyConfig {
    /// Where the login listens.
    pub login: SocketAddr,
    /// The server's name in the server list (spaces allowed; sent as `^`).
    pub server_name: String,
    /// The channels, in server-list order.
    pub channels: Vec<ChannelConfig>,
    /// The client version the server accepts (`docs/spec/connection/login.md`, "Client version"); `None` accepts any.
    pub client_version: Option<String>,
    /// Whether the server starts in maintenance: only trial game masters and above may sign in.
    pub maintenance: bool,
    /// Timeouts of the phases of a connection.
    pub timeouts: Timeouts,
    /// Limits per address and per connection.
    pub limits: Limits,
    /// How long a session key from the server list stays valid for the channel handshake.
    pub session_key_lifetime: Duration,
    /// How long a redeemed launcher code keeps signing in again (the client sends it again when it comes back to the
    /// server list).
    pub launcher_code_acceptance: Duration,
    /// How long an account waits between two character creations.
    pub creation_cooldown: Duration,
    /// Words a player's new character name must not contain (lower case; content data, see the selection spec).
    pub forbidden_names: Vec<String>,
    /// The texts of the character screen's dialogs.
    pub texts: Texts,
    /// What new characters start with.
    pub starting: Starting,
}

/// One channel of the server.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelConfig {
    /// Its number in the server list, from 1.
    pub id: ChannelId,
    /// Where it listens (port 0 picks a free port, for tests).
    pub bind: SocketAddr,
    /// The IPv4 address the server list gives clients (the port is the one bound).
    pub public_address: Ipv4Addr,
    /// How many sessions it takes; moderators and above may enter a full channel.
    pub capacity: usize,
}

/// Timeouts of a connection's phases.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Timeouts {
    /// A login connection's whole life: the login packet must arrive within it.
    pub login: Duration,
    /// From a channel connection's accept to the end of its three handshake lines.
    pub handshake: Duration,
    /// The longest silence on a channel after the handshake; the client sends a keep-alive every 10 seconds.
    pub idle: Duration,
    /// How long a session whose connection ended waits for the world's final save of its character before it counts
    /// as gone (an error in the log); a login of the account waits as long at most.
    pub leave: Duration,
}

/// Limits per address and per connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Limits {
    /// Connections open at once per address, all ports together.
    pub connections_per_address: usize,
    /// How fast an address may open connections.
    pub connection_rate: RateLimit,
    /// How fast an address may try a password or a launcher code (login packets, channel handshakes, deletions).
    pub login_attempts: RateLimit,
    /// Per connection: packet size, output queue, write timeout.
    pub connection: ConnectionSettings,
    /// Per session in the world: the most bytes of packet lines waiting for the world, each line costing its length
    /// plus [`LINE_COST`](crate::LINE_COST); more disconnects the client (a flood). At least one longest packet
    /// (`connection.frame_limit`) must fit.
    pub inbound: usize,
}

/// The starting values of each kind of new character (content data, defaults in code: `StartingValues`).
#[derive(Debug, Clone, PartialEq)]
pub struct Starting {
    /// A character from `Char_NEW`.
    pub adventurer: StartingValues,
    /// A character from `Char_NEW_JOB`.
    pub martial_artist: StartingValues,
}

impl Default for Starting {
    fn default() -> Self {
        Self {
            adventurer: StartingValues::adventurer(),
            martial_artist: StartingValues::martial_artist(),
        }
    }
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            login: Duration::from_secs(30),
            handshake: Duration::from_secs(30),
            idle: Duration::from_secs(60),
            leave: Duration::from_secs(30),
        }
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            connections_per_address: 16,
            connection_rate: RateLimit {
                burst: 20,
                refill: Duration::from_millis(500),
            },
            login_attempts: RateLimit {
                burst: 10,
                refill: Duration::from_secs(6),
            },
            connection: ConnectionSettings::default(),
            inbound: 32 * 1024,
        }
    }
}

impl LobbyConfig {
    /// The defaults, with the login on `login` and these channels.
    #[must_use]
    pub fn new(login: SocketAddr, server_name: impl Into<String>, channels: Vec<ChannelConfig>) -> Self {
        Self {
            login,
            server_name: server_name.into(),
            channels,
            client_version: None,
            maintenance: false,
            timeouts: Timeouts::default(),
            limits: Limits::default(),
            session_key_lifetime: Duration::from_secs(240),
            launcher_code_acceptance: Duration::from_secs(12 * 3600),
            creation_cooldown: Duration::from_secs(20 * 60),
            forbidden_names: Vec::new(),
            texts: Texts::default(),
            starting: Starting::default(),
        }
    }
}
