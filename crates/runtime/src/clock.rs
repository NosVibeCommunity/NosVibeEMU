//! [`Clock`]: where the shards' [`GameTime`] comes from.

use crate::config::ClockMode;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, Instant};
use world::GameTime;

/// The shards' clock, shared by every shard thread: milliseconds since the runtime started, from the machine's
/// monotonic clock, or a manual clock that moves only when told to.
#[derive(Debug)]
pub struct Clock {
    mode: ClockMode,
    start: Instant,
    /// The manual clock's time, in milliseconds.
    manual: AtomicU64,
}

impl Clock {
    /// A clock at time zero.
    #[must_use]
    pub fn new(mode: ClockMode) -> Self {
        Self {
            mode,
            start: Instant::now(),
            manual: AtomicU64::new(0),
        }
    }

    /// Its mode.
    #[must_use]
    pub const fn mode(&self) -> ClockMode {
        self.mode
    }

    /// The time now.
    #[must_use]
    pub fn now(&self) -> GameTime {
        match self.mode {
            ClockMode::Real => {
                let elapsed = self.start.elapsed().as_millis();
                GameTime::from_millis(u64::try_from(elapsed).unwrap_or(u64::MAX))
            }
            ClockMode::Manual => GameTime::from_millis(self.manual.load(Ordering::Acquire)),
        }
    }

    /// Moves a manual clock `ms` forward and returns the new time; a real clock does not move (`None`).
    pub fn advance(&self, ms: u64) -> Option<GameTime> {
        match self.mode {
            ClockMode::Real => None,
            ClockMode::Manual => {
                let before = self
                    .manual
                    .try_update(Ordering::AcqRel, Ordering::Acquire, |now| Some(now.saturating_add(ms)))
                    .unwrap_or_else(|now| now);
                Some(GameTime::from_millis(before.saturating_add(ms)))
            }
        }
    }

    /// How long a shard may sleep, at `now`, before `deadline` is due: `None` when it may sleep until a message comes
    /// (no deadline, or a manual clock that will not reach it on its own), zero when it is due.
    #[must_use]
    pub fn wait_until(&self, now: GameTime, deadline: Option<GameTime>) -> Option<Duration> {
        let deadline = deadline?;
        if deadline <= now {
            return Some(Duration::ZERO);
        }
        match self.mode {
            ClockMode::Real => Some(Duration::from_millis(deadline.millis_since(now))),
            ClockMode::Manual => None,
        }
    }
}
