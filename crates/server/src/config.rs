//! The configuration file (TOML): what the operator sets. `crates/server/dev.toml` is the development example;
//! `docs/spec/connection/sessions.md`, "Configuration", describes every key.

use ids::ChannelId;
use lobby::{ChannelConfig, LobbyConfig};
use net::RateLimit;
use serde::Deserialize;
use std::fmt;
use std::net::{Ipv4Addr, SocketAddr};
use std::time::Duration;

/// The environment variable that overrides `database.url`, so a password need not sit in the file.
pub const DATABASE_URL_VAR: &str = "NOSVIBE_DATABASE_URL";

/// The whole file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Config {
    /// The server itself.
    pub server: ServerSection,
    /// The login port.
    pub login: LoginSection,
    /// The channels, in server-list order.
    #[serde(default)]
    pub channels: Vec<ChannelSection>,
    /// The database.
    pub database: DatabaseSection,
    /// Timeouts (defaults when absent).
    #[serde(default)]
    pub timeouts: TimeoutsSection,
    /// Limits (defaults when absent).
    #[serde(default)]
    pub limits: LimitsSection,
    /// The character screen (defaults when absent).
    #[serde(default)]
    pub characters: CharactersSection,
}

/// `[server]`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ServerSection {
    /// The name in the server list.
    pub name: String,
    /// The most detailed log level printed: `error`, `warn`, `info`, `debug` or `trace`.
    #[serde(default = "default_log")]
    pub log: String,
    /// Whether the server starts in maintenance.
    #[serde(default)]
    pub maintenance: bool,
    /// The client version accepted; absent accepts any (development only).
    #[serde(default)]
    pub client_version: Option<String>,
    /// Worker threads of the network runtime.
    #[serde(default = "default_workers")]
    pub workers: usize,
}

/// `[login]`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LoginSection {
    /// Where the login listens.
    pub bind: SocketAddr,
}

/// One `[[channels]]` entry.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChannelSection {
    /// Its number, from 1.
    pub id: u8,
    /// Where it listens.
    pub bind: SocketAddr,
    /// The IPv4 address the server list gives clients.
    pub public_address: Ipv4Addr,
    /// How many sessions it takes.
    #[serde(default = "default_capacity")]
    pub capacity: usize,
}

/// `[database]`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatabaseSection {
    /// A `postgres://` URL; [`DATABASE_URL_VAR`] overrides it.
    pub url: String,
    /// Connections in the pool at most.
    #[serde(default = "default_max_connections")]
    pub max_connections: u32,
}

/// `[timeouts]`, in seconds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct TimeoutsSection {
    /// A login connection's whole life.
    pub login_seconds: u64,
    /// A channel connection's handshake.
    pub handshake_seconds: u64,
    /// The longest silence on a channel.
    pub idle_seconds: u64,
    /// How long a session key waits for its handshake.
    pub session_key_seconds: u64,
    /// How long the stop waits for connections to end.
    pub shutdown_seconds: u64,
}

/// `[limits]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct LimitsSection {
    /// Connections open at once per address.
    pub connections_per_address: usize,
    /// Connections an address may open in a row.
    pub connection_burst: u32,
    /// Milliseconds after which an address may open one more.
    pub connection_refill_ms: u64,
    /// Passwords and launcher codes an address may try in a row.
    pub login_attempt_burst: u32,
    /// Milliseconds after which an address may try one more.
    pub login_attempt_refill_ms: u64,
}

/// `[characters]`.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CharactersSection {
    /// Seconds between two creations of one account.
    pub creation_cooldown_seconds: u64,
    /// Words a player's new character name must not contain.
    pub forbidden_names: Vec<String>,
}

fn default_log() -> String {
    "info".into()
}

const fn default_workers() -> usize {
    4
}

const fn default_capacity() -> usize {
    500
}

const fn default_max_connections() -> u32 {
    8
}

impl Default for TimeoutsSection {
    fn default() -> Self {
        let lobby = lobby::Timeouts::default();
        Self {
            login_seconds: lobby.login.as_secs(),
            handshake_seconds: lobby.handshake.as_secs(),
            idle_seconds: lobby.idle.as_secs(),
            session_key_seconds: 240,
            shutdown_seconds: 10,
        }
    }
}

impl Default for LimitsSection {
    fn default() -> Self {
        let lobby = lobby::Limits::default();
        Self {
            connections_per_address: lobby.connections_per_address,
            connection_burst: lobby.connection_rate.burst,
            connection_refill_ms: millis(lobby.connection_rate.refill),
            login_attempt_burst: lobby.login_attempts.burst,
            login_attempt_refill_ms: millis(lobby.login_attempts.refill),
        }
    }
}

impl Default for CharactersSection {
    fn default() -> Self {
        Self {
            creation_cooldown_seconds: 20 * 60,
            forbidden_names: Vec::new(),
        }
    }
}

/// The range of every `timeouts.*_seconds`: a zero timeout would refuse everything, and a deadline far beyond a day
/// is a mistake (and could overflow the clock).
const TIMEOUT_SECONDS: std::ops::RangeInclusive<u64> = 1..=86_400;

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// The file is not a valid configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// The TOML does not parse or does not fit the structure; the parser's message.
    Syntax(String),
    /// A value is out of range; which one and why.
    Invalid(String),
}

impl fmt::Display for ConfigError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Syntax(message) => write!(f, "configuration: {message}"),
            Self::Invalid(message) => write!(f, "configuration: {message}"),
        }
    }
}

impl std::error::Error for ConfigError {}

impl Config {
    /// Reads a configuration from TOML text and checks its values.
    ///
    /// # Errors
    /// [`ConfigError`] when the text is not valid TOML, has unknown keys, or has values out of range.
    pub fn parse(text: &str) -> Result<Self, ConfigError> {
        let config: Self = toml::from_str(text).map_err(|e| ConfigError::Syntax(e.to_string()))?;
        config.check()?;
        Ok(config)
    }

    fn check(&self) -> Result<(), ConfigError> {
        let invalid = |message: String| Err(ConfigError::Invalid(message));
        let name = &self.server.name;
        if name.is_empty() || name.contains([':', '^']) || name.chars().any(char::is_control) {
            return invalid("server.name must be non-empty and hold no `:`, `^` or control character".into());
        }
        let t = &self.timeouts;
        for (key, seconds) in [
            ("login_seconds", t.login_seconds),
            ("handshake_seconds", t.handshake_seconds),
            ("idle_seconds", t.idle_seconds),
            ("session_key_seconds", t.session_key_seconds),
            ("shutdown_seconds", t.shutdown_seconds),
        ] {
            if !TIMEOUT_SECONDS.contains(&seconds) {
                return invalid(format!("timeouts.{key} must be 1 to 86400 (one day)"));
            }
        }
        if self.server.workers == 0 {
            return invalid("server.workers must be at least 1".into());
        }
        if log_level(&self.server.log).is_none() {
            return invalid(format!("server.log `{}` is not a level", self.server.log));
        }
        for (index, channel) in self.channels.iter().enumerate() {
            if channel.id == 0 {
                return invalid(format!("channels[{index}].id must be at least 1"));
            }
            if self.channels[..index].iter().any(|c| c.id == channel.id) {
                return invalid(format!("channel {} is listed twice", channel.id));
            }
            if channel.capacity == 0 {
                return invalid(format!("channel {} has no capacity", channel.id));
            }
        }
        if self.database.max_connections == 0 {
            return invalid("database.max_connections must be at least 1".into());
        }
        // The name is repeated for every channel: a list the client cannot take would end every login unanswered.
        if let Err(error) = lobby::check_server_list(&self.lobby()) {
            return invalid(format!(
                "server.name and the channels make the server list too long: {error}; shorten the name or list fewer \
                 channels"
            ));
        }
        Ok(())
    }

    /// The database URL: [`DATABASE_URL_VAR`] when set, else the file's.
    #[must_use]
    pub fn database_url(&self) -> String {
        std::env::var(DATABASE_URL_VAR).unwrap_or_else(|_| self.database.url.clone())
    }

    /// The most detailed log level printed.
    #[must_use]
    pub fn log_level(&self) -> tracing::Level {
        log_level(&self.server.log).unwrap_or(tracing::Level::INFO)
    }

    /// How long the stop waits for connections to end.
    #[must_use]
    pub fn shutdown_grace(&self) -> Duration {
        Duration::from_secs(self.timeouts.shutdown_seconds)
    }

    /// What the lobby is told.
    #[must_use]
    pub fn lobby(&self) -> LobbyConfig {
        let channels = self
            .channels
            .iter()
            .map(|channel| ChannelConfig {
                id: ChannelId::new(channel.id),
                bind: channel.bind,
                public_address: channel.public_address,
                capacity: channel.capacity,
            })
            .collect();
        let mut lobby = LobbyConfig::new(self.login.bind, self.server.name.clone(), channels);
        lobby.client_version.clone_from(&self.server.client_version);
        lobby.maintenance = self.server.maintenance;
        lobby.timeouts.login = Duration::from_secs(self.timeouts.login_seconds);
        lobby.timeouts.handshake = Duration::from_secs(self.timeouts.handshake_seconds);
        lobby.timeouts.idle = Duration::from_secs(self.timeouts.idle_seconds);
        lobby.session_key_lifetime = Duration::from_secs(self.timeouts.session_key_seconds);
        lobby.limits.connections_per_address = self.limits.connections_per_address;
        lobby.limits.connection_rate = RateLimit {
            burst: self.limits.connection_burst,
            refill: Duration::from_millis(self.limits.connection_refill_ms),
        };
        lobby.limits.login_attempts = RateLimit {
            burst: self.limits.login_attempt_burst,
            refill: Duration::from_millis(self.limits.login_attempt_refill_ms),
        };
        lobby.creation_cooldown = Duration::from_secs(self.characters.creation_cooldown_seconds);
        lobby.forbidden_names = self
            .characters
            .forbidden_names
            .iter()
            .map(|word| word.to_ascii_lowercase())
            .collect();
        lobby
    }
}

fn log_level(text: &str) -> Option<tracing::Level> {
    Some(match text {
        "error" => tracing::Level::ERROR,
        "warn" => tracing::Level::WARN,
        "info" => tracing::Level::INFO,
        "debug" => tracing::Level::DEBUG,
        "trace" => tracing::Level::TRACE,
        _ => return None,
    })
}
