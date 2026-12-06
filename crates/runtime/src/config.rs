//! [`RuntimeConfig`]: what the host is told by the server's configuration (`[world]` and `[content]`,
//! `docs/spec/world/saves.md` §1).
//!
//! Only operational values live here. The tunable game values the runtime's core reads (how long a map stays warm,
//! how often players are saved, the safe place) are content (`world.toml`), read by the shards at use.

use ids::ChannelId;
use std::path::PathBuf;
use std::time::Duration;

/// How the shards' clock runs.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ClockMode {
    /// Game time follows the monotonic clock of the machine from the start of the runtime.
    #[default]
    Real,
    /// Game time stands still until [`crate::Runtime::advance_clock`] moves it (development and agents: timers, saves
    /// and map wind-downs happen exactly when a test says so).
    Manual,
}

/// How the save worker retries a save the database refused for a passing reason (`docs/spec/world/saves.md` §3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SavePolicy {
    /// Attempts per snapshot, the first included; at least 1.
    pub attempts: u32,
    /// The wait before the second attempt; each further wait doubles.
    pub first_backoff: Duration,
    /// The longest wait between two attempts.
    pub max_backoff: Duration,
    /// How long the worker remembers a character after its last session let go and its saves were answered: the
    /// version and state it last wrote, so a session that read the character before that write landed enters with
    /// the written state (`docs/spec/world/saves.md` §4). `ZERO` forgets it at once.
    pub remember: Duration,
}

/// The default [`SavePolicy::remember`]: ten minutes, far longer than a client takes from `select` to `game_start`.
pub const DEFAULT_REMEMBER: Duration = Duration::from_secs(600);

impl Default for SavePolicy {
    /// Eight attempts, waiting 0.1, 0.2, 0.4, 0.8, 1.6, 2, 2 s in between: about 7 s of waits, well inside the
    /// lobby's 30 s bound on a leaving session (`timeouts.leave_seconds`). A character is remembered for 10 minutes
    /// after its last save.
    fn default() -> Self {
        Self {
            attempts: 8,
            first_backoff: Duration::from_millis(100),
            max_backoff: Duration::from_secs(2),
            remember: DEFAULT_REMEMBER,
        }
    }
}

impl SavePolicy {
    /// The wait after the `failed`-th failed attempt (from 1).
    #[must_use]
    pub fn backoff(&self, failed: u32) -> Duration {
        let doublings = failed.saturating_sub(1).min(31);
        self.first_backoff.saturating_mul(1 << doublings).min(self.max_backoff)
    }
}

/// Everything the runtime needs besides content, systems and storage.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RuntimeConfig {
    /// The channels of the server, in the order of the configuration: dealt round-robin over the shards (D18).
    pub channels: Vec<ChannelId>,
    /// How many shard threads; at least 1.
    pub shards: usize,
    /// The world's seed: each shard's generator is derived from it and the shard's index.
    pub seed: u64,
    /// The tick of active map instances, in milliseconds (only when a system has a tick handler).
    pub tick_ms: u32,
    /// The clock.
    pub clock: ClockMode,
    /// The save worker's retries.
    pub saves: SavePolicy,
    /// The most messages that a shard's inbox admits from the outside at once (entries, commands, inspections):
    /// beyond it they are refused until the shard catches up. Exits, save answers, packet wakes, clock wakes and the
    /// stop are never refused (see `docs/spec/world/saves.md` §2).
    pub inbox_limit: usize,
    /// The folder `record.stop` writes recordings to (`docs/spec/toolkit/recorder.md`); created when needed.
    pub recordings: PathBuf,
    /// The content's sources, the versions kept and the change log (`docs/spec/content/reload.md` §8).
    pub content: ContentConfig,
    /// When a new day begins: the shards' `DayChanged` (`docs/spec/specialists/points.md` §3).
    pub day: DayConfig,
}

/// When a new game day begins (`[world] day_starts_at`, `[world] utc_offset_minutes`): the specialist points refill
/// once per day (D109).
///
/// Source: reference server, the specialist point refill (every day at 00:01, the server's time).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DayConfig {
    /// Minutes after local midnight the day begins at: 1 (00:01).
    pub starts_at_minutes: u16,
    /// The server's time zone as minutes east of UTC: 0. A fixed offset: summer time is not followed (the standard
    /// library has no time zones; `docs/spec/specialists/points.md`, question 2).
    pub utc_offset_minutes: i16,
}

impl Default for DayConfig {
    fn default() -> Self {
        Self {
            starts_at_minutes: 1,
            utc_offset_minutes: 0,
        }
    }
}

impl DayConfig {
    /// The day number of a wall-clock time (microseconds since the Unix epoch): days since 1970-01-01 in the
    /// configured zone, each beginning at the configured time. Never below 1 for a time after 1970-01-02, so 0 stays
    /// "never refilled".
    #[must_use]
    pub fn day_of(self, unix_micros: i64) -> u32 {
        const MICROS_PER_MINUTE: i64 = 60_000_000;
        const MINUTES_PER_DAY: i64 = 1_440;
        let minutes = unix_micros.div_euclid(MICROS_PER_MINUTE) + i64::from(self.utc_offset_minutes)
            - i64::from(self.starts_at_minutes);
        u32::try_from(minutes.div_euclid(MINUTES_PER_DAY).max(0)).unwrap_or(u32::MAX)
    }
}

/// Where the content comes from and what the host keeps of its changes: `[world] content` and `[content]`
/// (`docs/spec/content/reload.md` §8).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentConfig {
    /// The content folder the server started from, which `content.apply` rescans; none for content built in code (a
    /// test), which only change sets sent to it change.
    pub folder: Option<PathBuf>,
    /// Whether the development watcher applies the folder's changes by itself (development only).
    pub watch: bool,
    /// How often the watcher looks at the folder, in milliseconds.
    pub watch_ms: u32,
    /// How many versions are kept, the current one included (at least 1): what `content.rollback` can go back to.
    pub retain: usize,
    /// The change log's file; none keeps the last changes in memory only.
    pub log: Option<PathBuf>,
    /// How long the content service waits for the shards and the database ([`ContentWaits::DEFAULT`]; shorter in
    /// tests). Not in the configuration file.
    pub waits: ContentWaits,
    /// A production server: a change that removes item definitions with instances (saved or live) is refused
    /// (`docs/spec/content/reload.md` §2, D67); the server's mode, not a key of `[content]`.
    pub production: bool,
}

/// How long the content service waits (`docs/spec/content/reload.md` §6).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentWaits {
    /// For every shard's answer to the dry run: an apply a shard did not answer is refused.
    pub impact: Duration,
    /// For every shard to settle a commit: one that did not is reported `unsettled`, the commit stays.
    pub settle: Duration,
    /// For the characters saved on the maps a change removes: none counted is a warning.
    pub saved: Duration,
    /// For every shard's answer to `content.check` and to the pins `content.status` lists.
    pub ask: Duration,
}

impl ContentWaits {
    /// 10 s for the dry run and the settling, 3 s for the saved characters, 5 s for a check or the pins.
    pub const DEFAULT: Self = Self {
        impact: Duration::from_secs(10),
        settle: Duration::from_secs(10),
        saved: Duration::from_secs(3),
        ask: Duration::from_secs(5),
    };
}

impl Default for ContentWaits {
    fn default() -> Self {
        Self::DEFAULT
    }
}

impl Default for ContentConfig {
    /// No folder, no watcher (looking every second when on), 8 versions kept, the change log in memory only, not
    /// production.
    fn default() -> Self {
        Self {
            folder: None,
            watch: false,
            watch_ms: crate::content::DEFAULT_WATCH_MS,
            retain: content::Versions::DEFAULT_RETAIN,
            log: None,
            waits: ContentWaits::DEFAULT,
            production: false,
        }
    }
}

/// The default [`RuntimeConfig::recordings`], relative to the working directory.
pub const DEFAULT_RECORDINGS: &str = "recordings";

/// The default [`RuntimeConfig::inbox_limit`]: four steps' worth of messages ([`crate::host`]'s budget is 1024).
pub const DEFAULT_INBOX_LIMIT: usize = 4096;

impl RuntimeConfig {
    /// The defaults for `channels`: `min(channels, 2)` shards (at least 1), seed 0, the shard's default tick, the
    /// real clock, the default retries, recordings in `recordings/`, the default [`ContentConfig`].
    #[must_use]
    pub fn new(channels: Vec<ChannelId>) -> Self {
        Self {
            shards: default_shards(channels.len()),
            channels,
            seed: 0,
            tick_ms: shard::DEFAULT_TICK_MS,
            clock: ClockMode::Real,
            saves: SavePolicy::default(),
            inbox_limit: DEFAULT_INBOX_LIMIT,
            recordings: PathBuf::from(DEFAULT_RECORDINGS),
            content: ContentConfig::default(),
            day: DayConfig::default(),
        }
    }
}

/// The default number of shards for `channels` channels: one per channel up to two (D18: tokio keeps its own few
/// threads; two shards are far inside the step budget at this phase's load).
#[must_use]
pub const fn default_shards(channels: usize) -> usize {
    if channels < 1 {
        1
    } else if channels > 2 {
        2
    } else {
        channels
    }
}

#[cfg(test)]
mod tests {
    use super::DayConfig;

    const MINUTE: i64 = 60_000_000;
    const DAY: i64 = 1_440 * MINUTE;

    #[test]
    fn a_day_begins_at_its_configured_minute_in_the_configured_zone() {
        let day = DayConfig::default();
        // 1970-01-11 00:00 UTC is still day 9; 00:01 starts day 10.
        assert_eq!(day.day_of(10 * DAY), 9);
        assert_eq!(day.day_of(10 * DAY + MINUTE - 1), 9);
        assert_eq!(day.day_of(10 * DAY + MINUTE), 10);
        // An hour east of UTC: 23:01 UTC the evening before is 00:01 there.
        let east = DayConfig {
            utc_offset_minutes: 60,
            ..day
        };
        assert_eq!(east.day_of(10 * DAY - 59 * MINUTE), 10);
        assert_eq!(east.day_of(10 * DAY - 60 * MINUTE), 9);
        // Before the epoch: day 0, never negative.
        assert_eq!(day.day_of(-DAY), 0);
    }
}
