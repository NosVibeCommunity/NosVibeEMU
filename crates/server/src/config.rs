//! The configuration file (TOML): what the operator sets. `crates/server/dev.toml` is the development example;
//! `docs/spec/connection/sessions.md`, "Configuration", describes every key.

use ids::ChannelId;
use lobby::{ChannelConfig, LobbyConfig};
use net::RateLimit;
use runtime::{ClockMode, ContentConfig, RuntimeConfig};
use serde::Deserialize;
use std::fmt;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::time::Duration;

/// The environment variable that overrides `database.url`, so a password need not sit in the file.
pub const DATABASE_URL_VAR: &str = "NOSVIBE_DATABASE_URL";

/// The environment variable that overrides `control.token`, so the token need not sit in the file.
pub const CONTROL_TOKEN_VAR: &str = "NOSVIBE_CONTROL_TOKEN";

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
    /// The world (defaults when absent).
    #[serde(default)]
    pub world: WorldSection,
    /// The content's live reload: watcher, versions kept, change log (defaults when absent).
    #[serde(default)]
    pub content: ContentSection,
    /// The operator's front ends (defaults when absent: MCP off).
    #[serde(default)]
    pub control: ControlSection,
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
    /// `production` (the default) or `development`: development registers the development commands (fixtures,
    /// injected packets, the clock); production leaves them out, and every front end (MCP included) runs the others
    /// (decision D32, `docs/spec/toolkit/commands.md` §4).
    #[serde(default)]
    pub mode: ServerMode,
}

/// `server.mode`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ServerMode {
    /// A server players use.
    #[default]
    Production,
    /// A server for development, tests and agents.
    Development,
}

/// `[control]`: the operator's front ends (`docs/spec/toolkit/commands.md`). Its `Debug` hides the token.
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ControlSection {
    /// Where MCP listens, on a loopback address; absent: MCP is off.
    pub mcp_bind: Option<SocketAddr>,
    /// The bearer token MCP requires: 32 to 256 printable ASCII characters; [`CONTROL_TOKEN_VAR`] overrides it.
    pub token: Option<String>,
    /// MCP connections open at once; one more is closed at once.
    pub max_connections: usize,
}

impl fmt::Debug for ControlSection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ControlSection")
            .field("mcp_bind", &self.mcp_bind)
            .field("token", &self.token.as_ref().map(|_| "(hidden)"))
            .field("max_connections", &self.max_connections)
            .finish()
    }
}

impl Default for ControlSection {
    fn default() -> Self {
        Self {
            mcp_bind: None,
            token: None,
            max_connections: control::http::HttpLimits::default().max_connections,
        }
    }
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

/// `[database]`. Its `Debug` hides the URL (it may hold a password).
#[derive(Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct DatabaseSection {
    /// A `postgres://` URL; [`DATABASE_URL_VAR`] overrides it.
    pub url: String,
    /// Connections in the pool at most.
    #[serde(default = "default_max_connections")]
    pub max_connections: u32,
}

impl fmt::Debug for DatabaseSection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("DatabaseSection")
            .field("url", &"(hidden)")
            .field("max_connections", &self.max_connections)
            .finish()
    }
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
    /// How long a session whose connection ended waits for the world's final save of its character.
    pub leave_seconds: u64,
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
    /// Bytes of packet lines a session in the world may have waiting for its shard (each line costs its length plus
    /// [`lobby::LINE_COST`]).
    pub inbound_bytes: usize,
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

/// `[world]`: the operational settings of the world. Its tunable game values (how long a map stays warm, how often
/// players are saved, the safe place) are content (`world.toml`), not configuration (`docs/spec/world/saves.md` §1).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct WorldSection {
    /// The content folder; a relative path is read from the configuration file's folder.
    pub content: PathBuf,
    /// Shard threads; absent: one per channel, at most two.
    pub shards: Option<usize>,
    /// The seed of the shards' generators; absent: a new one at each start (logged).
    pub seed: Option<u64>,
    /// `real`, or `manual` (time moves only when told to: development and agents).
    pub clock: ClockSetting,
    /// The folder `record.stop` writes recordings to; a relative path is read from the configuration file's folder
    /// (`docs/spec/toolkit/recorder.md`).
    pub recordings: PathBuf,
    /// When a game day begins, `HH:MM` in the server's time zone (`docs/spec/specialists/points.md` §3): `00:01`.
    pub day_starts_at: String,
    /// The server's time zone as minutes east of UTC: 0.
    pub utc_offset_minutes: i16,
}

/// `[content]`: how the content folder (`world.content`) is watched, how many versions are kept and where changes are
/// logged (`docs/spec/content/reload.md` §8, `docs/spec/world/saves.md` §1).
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ContentSection {
    /// Whether the folder is watched and its changes applied by themselves; development only (decision D45).
    pub watch: bool,
    /// How often the watcher looks at the folder, in milliseconds.
    pub watch_ms: u32,
    /// Versions kept, the current one included: what `content.rollback` can go back to.
    pub retain: usize,
    /// The change log's file (JSON lines); a relative path is read from the configuration file's folder.
    pub log: PathBuf,
}

impl Default for ContentSection {
    fn default() -> Self {
        Self {
            watch: false,
            watch_ms: runtime::DEFAULT_WATCH_MS,
            retain: content::Versions::DEFAULT_RETAIN,
            log: PathBuf::from(runtime::DEFAULT_LOG),
        }
    }
}

/// The range of `content.watch_ms`: a look is a few hundred `stat` calls, so not much more often than ten times a
/// second, and a watcher slower than a minute is no help.
pub const WATCH_MS: std::ops::RangeInclusive<u32> = 100..=60_000;

/// The range of `content.retain`: the current version at least; each kept version holds what it does not share with
/// the others (a few kilobytes after a small change, the changed grids after a large one).
pub const RETAIN: std::ops::RangeInclusive<usize> = 1..=64;

/// `world.clock`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ClockSetting {
    /// The machine's clock.
    #[default]
    Real,
    /// Moves only when told to.
    Manual,
}

impl Default for WorldSection {
    fn default() -> Self {
        Self {
            content: PathBuf::from("content"),
            shards: None,
            seed: None,
            clock: ClockSetting::Real,
            recordings: PathBuf::from(runtime::DEFAULT_RECORDINGS),
            day_starts_at: "00:01".into(),
            utc_offset_minutes: 0,
        }
    }
}

/// The minutes after midnight of an `HH:MM` time.
fn day_minutes(text: &str) -> Option<u16> {
    let (hours, minutes) = text.split_once(':')?;
    let (hours, minutes): (u16, u16) = (hours.parse().ok()?, minutes.parse().ok()?);
    (hours < 24 && minutes < 60 && text.len() == 5).then_some(hours * 60 + minutes)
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
            leave_seconds: lobby.leave.as_secs(),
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
            inbound_bytes: lobby.inbound,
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

/// The most bytes of decoded text (UTF-8) one byte of a client's packed frame can stand for. A literal chunk holds 126
/// codepage bytes in 127 frame bytes, and an upper-half character of a Windows-125x codepage (`€`, `ł`, `ж`, ...) is
/// up to three bytes in UTF-8 (they are all in the Basic Multilingual Plane); a nibble chunk holds two ASCII
/// characters per byte. The inbound queue charges a line's decoded bytes (`lobby::InboundSender::push`), so its limit
/// is sized for this worst case (`docs/spec/connection/sessions.md` §8).
const UTF8_BYTES_PER_FRAME_BYTE: usize = 3;

/// The largest `control.max_connections`: MCP is for a few operators and agents on the machine.
pub const MAX_CONTROL_CONNECTIONS: usize = 64;

/// The largest `limits.inbound_bytes`: far above any burst a client sends, and a bound on what a flooding session
/// can make the server hold (twice this, the queue's two buffers).
pub const MAX_INBOUND_BYTES: usize = 1024 * 1024;

fn millis(duration: Duration) -> u64 {
    u64::try_from(duration.as_millis()).unwrap_or(u64::MAX)
}

/// The file is not a valid configuration.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ConfigError {
    /// The TOML does not parse or does not fit the structure: where (line and column) and the parser's reason, never
    /// the file's text (a line may hold the token or the database's password; [`syntax_error`]).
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
        let config: Self = toml::from_str(text).map_err(|e| syntax_error(text, &e))?;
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
            ("leave_seconds", t.leave_seconds),
        ] {
            if !TIMEOUT_SECONDS.contains(&seconds) {
                return invalid(format!("timeouts.{key} must be 1 to 86400 (one day)"));
            }
        }
        if self.server.workers == 0 {
            return invalid("server.workers must be at least 1".into());
        }
        if day_minutes(&self.world.day_starts_at).is_none() {
            return invalid("world.day_starts_at must be a time `HH:MM`".into());
        }
        if !(-720..=840).contains(&self.world.utc_offset_minutes) {
            return invalid("world.utc_offset_minutes must be -720 to 840".into());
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
        // At least one longest packet must fit as the queue counts it (its decoded text), or the client's largest
        // packet would count as a flood.
        let smallest_inbound =
            UTF8_BYTES_PER_FRAME_BYTE * net::ConnectionSettings::default().frame_limit + lobby::LINE_COST;
        if !(smallest_inbound..=MAX_INBOUND_BYTES).contains(&self.limits.inbound_bytes) {
            return invalid(format!(
                "limits.inbound_bytes must be {smallest_inbound} (one longest packet) to {MAX_INBOUND_BYTES}"
            ));
        }
        if let Some(shards) = self.world.shards
            && (shards == 0 || shards > self.channels.len().max(1))
        {
            return invalid(format!(
                "world.shards must be 1 to the number of channels ({}): a shard owns whole channels",
                self.channels.len().max(1)
            ));
        }
        // The manual clock bends a live world (time stands still until told to move): development only (owner,
        // 2026-12-04; `docs/spec/world/saves.md` §1).
        if self.world.clock == ClockSetting::Manual && self.server.mode == ServerMode::Production {
            return invalid(
                "world.clock = \"manual\" is for development: set server.mode = \"development\" or use the real clock"
                    .into(),
            );
        }
        // The watcher applies whatever lands in the folder: production applies a checked-out release by command, after a
        // dry run (decision D45; owner question 3 of docs/plan/phase-3.md).
        if self.content.watch && self.server.mode == ServerMode::Production {
            return invalid(
                "content.watch is for development: set server.mode = \"development\", or apply releases with \
                 content.apply"
                    .into(),
            );
        }
        if !WATCH_MS.contains(&self.content.watch_ms) {
            return invalid(format!(
                "content.watch_ms must be {} to {}",
                WATCH_MS.start(),
                WATCH_MS.end()
            ));
        }
        if !RETAIN.contains(&self.content.retain) {
            return invalid(format!("content.retain must be {} to {}", RETAIN.start(), RETAIN.end()));
        }
        if self.content.log.as_os_str().is_empty() {
            return invalid("content.log must name a file".into());
        }
        if self.database.max_connections == 0 {
            return invalid("database.max_connections must be at least 1".into());
        }
        if let Some(bind) = self.control.mcp_bind
            && !bind.ip().is_loopback()
        {
            // MCP serves this machine only (decision D32, `docs/spec/toolkit/commands.md` §4).
            return invalid(format!(
                "control.mcp_bind {bind} must be a loopback address (127.0.0.1 or ::1)"
            ));
        }
        if let Some(token) = &self.control.token
            && control::http::Token::new(token).is_err()
        {
            return invalid(format!(
                "control.token must be {} to {} printable ASCII characters without spaces",
                control::http::MIN_TOKEN_LEN,
                control::http::MAX_TOKEN_LEN
            ));
        }
        if !(1..=MAX_CONTROL_CONNECTIONS).contains(&self.control.max_connections) {
            return invalid(format!(
                "control.max_connections must be 1 to {MAX_CONTROL_CONNECTIONS}"
            ));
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

    /// The token MCP requires: [`CONTROL_TOKEN_VAR`] when set, else the file's; `None` when neither is set.
    ///
    /// # Errors
    /// [`ConfigError::Invalid`] when the variable's token is not valid (the file's was checked on reading).
    pub fn control_token(&self) -> Result<Option<control::http::Token>, ConfigError> {
        let text = match std::env::var(CONTROL_TOKEN_VAR) {
            Ok(text) => text,
            Err(_) => match &self.control.token {
                Some(text) => text.clone(),
                None => return Ok(None),
            },
        };
        control::http::Token::new(&text).map(Some).map_err(|_| {
            ConfigError::Invalid(format!(
                "{CONTROL_TOKEN_VAR} must be {} to {} printable ASCII characters without spaces",
                control::http::MIN_TOKEN_LEN,
                control::http::MAX_TOKEN_LEN
            ))
        })
    }

    /// The commands' mode.
    #[must_use]
    pub const fn mode(&self) -> control::Mode {
        match self.server.mode {
            ServerMode::Production => control::Mode::Production,
            ServerMode::Development => control::Mode::Development,
        }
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
        lobby.timeouts.leave = Duration::from_secs(self.timeouts.leave_seconds);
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
        lobby.limits.inbound = self.limits.inbound_bytes;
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

impl Config {
    /// What the world's runtime is told; `seed` is used when the file sets none.
    #[must_use]
    pub fn runtime(&self, seed: u64) -> RuntimeConfig {
        let channels = self.channels.iter().map(|c| ChannelId::new(c.id)).collect();
        let mut config = RuntimeConfig::new(channels);
        if let Some(shards) = self.world.shards {
            config.shards = shards;
        }
        config.seed = self.world.seed.unwrap_or(seed);
        config.clock = match self.world.clock {
            ClockSetting::Real => ClockMode::Real,
            ClockSetting::Manual => ClockMode::Manual,
        };
        config.day = runtime::DayConfig {
            starts_at_minutes: day_minutes(&self.world.day_starts_at).unwrap_or(1),
            utc_offset_minutes: self.world.utc_offset_minutes,
        };
        config
    }

    /// The recordings folder: `world.recordings`, read from `config_dir` when relative.
    #[must_use]
    pub fn recordings_path(&self, config_dir: &Path) -> PathBuf {
        config_dir.join(&self.world.recordings)
    }

    /// The content folder: `world.content`, read from `config_dir` when relative.
    #[must_use]
    pub fn content_path(&self, config_dir: &Path) -> PathBuf {
        config_dir.join(&self.world.content)
    }

    /// What the runtime is told of the content (`world.content` and `[content]`), paths read from `config_dir` when
    /// relative.
    #[must_use]
    pub fn content(&self, config_dir: &Path) -> ContentConfig {
        ContentConfig {
            folder: Some(self.content_path(config_dir)),
            watch: self.content.watch,
            watch_ms: self.content.watch_ms,
            retain: self.content.retain,
            log: Some(config_dir.join(&self.content.log)),
            production: self.server.mode == ServerMode::Production,
            ..ContentConfig::default()
        }
    }
}

/// A parse error as the operator sees it: the line and column, and the parser's reason up to its first quoted part.
///
/// The parser's own rendering quotes the whole line, and its reason may quote the value it read (``invalid type:
/// integer `123…` ``, `invalid type: string "…"`, ``unknown variant `…` ``): either may be the MCP token or the
/// database URL with its password, and `server run` prints the error to standard error. So the reason is cut at its
/// first quote (`` ` `` or `"`), and a note says so. *Council L1.*
fn syntax_error(text: &str, error: &toml::de::Error) -> ConfigError {
    let reason = error.message().lines().next().unwrap_or("").trim();
    let reason = match reason.find(['`', '"']) {
        Some(quote) => format!(
            "{} (quoted text not shown)",
            reason[..quote].trim_end().trim_end_matches(',')
        ),
        None => reason.to_owned(),
    };
    let reason: String = reason.chars().filter(|c| !c.is_control()).collect();
    match error.span() {
        Some(span) => {
            let before = text.get(..span.start).unwrap_or(text);
            let line = before.matches('\n').count() + 1;
            let column = before.rsplit('\n').next().unwrap_or("").chars().count() + 1;
            ConfigError::Syntax(format!("line {line}, column {column}: {reason}"))
        }
        None => ConfigError::Syntax(reason),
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
