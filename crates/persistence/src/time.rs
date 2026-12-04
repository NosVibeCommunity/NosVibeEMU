//! [`Timestamp`]: a point in time as the database stores it.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

/// A point in time in whole microseconds since the Unix epoch (UTC), the resolution of PostgreSQL's `timestamptz`.
///
/// Its range is [`Timestamp::MIN`] to [`Timestamp::MAX`]: the earliest `timestamptz` up to the largest 64-bit count of
/// microseconds. Every constructor saturates at those ends, so both backends store every timestamp exactly and it reads
/// back equal to what was written. Repository calls that
/// depend on the time take it as an argument instead of reading the clock, so tests can choose it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Timestamp(i64);

impl Timestamp {
    /// The earliest timestamp: 4714-11-24 BC 00:00:00 UTC (Julian day 0), PostgreSQL's earliest `timestamptz`, in any
    /// session time zone. A microsecond earlier is out of its range.
    pub const MIN: Self = Self(-210_866_803_200_000_000);

    /// The latest timestamp: `i64::MAX` microseconds, about the year 294,247 (PostgreSQL's `timestamptz` goes a little
    /// further).
    pub const MAX: Self = Self(i64::MAX);

    /// The timestamp `micros` microseconds after the Unix epoch (before it when negative), saturating at
    /// [`Timestamp::MIN`].
    #[must_use]
    pub const fn from_unix_micros(micros: i64) -> Self {
        if micros < Self::MIN.0 { Self::MIN } else { Self(micros) }
    }

    /// Microseconds since the Unix epoch.
    #[must_use]
    pub const fn unix_micros(self) -> i64 {
        self.0
    }

    /// The current wall-clock time, truncated to microseconds.
    #[must_use]
    pub fn now() -> Self {
        Self::from_system_time(SystemTime::now())
    }

    /// `time` truncated to microseconds, saturating at the ends of the range ([`Timestamp::MIN`], [`Timestamp::MAX`]).
    #[must_use]
    pub fn from_system_time(time: SystemTime) -> Self {
        let micros = |d: Duration| i64::try_from(d.as_micros()).unwrap_or(i64::MAX);
        match time.duration_since(UNIX_EPOCH) {
            Ok(after) => Self::from_unix_micros(micros(after)),
            // Before the epoch: round towards the past, like PostgreSQL does for negative timestamps.
            Err(before) => {
                let before = before.duration();
                let whole = micros(before);
                let partial = before.subsec_nanos() % 1_000 != 0;
                Self::from_unix_micros(whole.saturating_neg().saturating_sub(i64::from(partial)))
            }
        }
    }

    /// The same point as a [`SystemTime`].
    #[must_use]
    pub fn to_system_time(self) -> SystemTime {
        let offset = Duration::from_micros(self.0.unsigned_abs());
        if self.0 >= 0 {
            UNIX_EPOCH + offset
        } else {
            UNIX_EPOCH - offset
        }
    }

    /// The timestamp `duration` later, saturating at the end of the range.
    #[must_use]
    pub fn saturating_add(self, duration: Duration) -> Self {
        let micros = i64::try_from(duration.as_micros()).unwrap_or(i64::MAX);
        Self(self.0.saturating_add(micros))
    }
}
