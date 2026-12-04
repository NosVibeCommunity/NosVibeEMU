//! [`Clock`]: where the shards' [`GameTime`] comes from.

use crate::config::ClockMode;
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant};
use world::GameTime;

/// The shards' clock, shared by every shard thread: milliseconds since the runtime started, from the machine's
/// monotonic clock, or a manual clock that moves only when told to.
///
/// A running clock can be frozen ([`Clock::freeze`]: it becomes manual at the time it shows) and a frozen one
/// resumed ([`Clock::resume`]: it runs on from the time it shows), for development (`time.freeze`,
/// `docs/spec/toolkit/commands.md`). Its time never goes back.
#[derive(Debug)]
pub struct Clock {
    start: Instant,
    state: Mutex<State>,
}

#[derive(Clone, Copy, Debug)]
struct State {
    /// Whether it stands still (manual).
    frozen: bool,
    /// While frozen, its time in milliseconds.
    at: u64,
    /// While running, its time is the milliseconds since `start` plus this: negative after it stood still a while,
    /// positive after it was moved by hand past the machine's clock.
    offset: i128,
}

impl Clock {
    /// A clock at time zero.
    #[must_use]
    pub fn new(mode: ClockMode) -> Self {
        Self {
            start: Instant::now(),
            state: Mutex::new(State {
                frozen: mode == ClockMode::Manual,
                at: 0,
                offset: 0,
            }),
        }
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Nothing panics while holding the lock.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The time of a running clock with `offset`.
    fn running(&self, offset: i128) -> u64 {
        let millis = i128::try_from(self.start.elapsed().as_millis()).unwrap_or(i128::MAX);
        u64::try_from(millis.saturating_add(offset).max(0)).unwrap_or(u64::MAX)
    }

    /// Its mode now: [`ClockMode::Manual`] while frozen.
    #[must_use]
    pub fn mode(&self) -> ClockMode {
        if self.state().frozen {
            ClockMode::Manual
        } else {
            ClockMode::Real
        }
    }

    /// The time now.
    #[must_use]
    pub fn now(&self) -> GameTime {
        let state = *self.state();
        GameTime::from_millis(if state.frozen {
            state.at
        } else {
            self.running(state.offset)
        })
    }

    /// Moves a frozen (manual) clock `ms` forward and returns the new time; a running clock does not move (`None`).
    pub fn advance(&self, ms: u64) -> Option<GameTime> {
        let mut state = self.state();
        if !state.frozen {
            return None;
        }
        state.at = state.at.saturating_add(ms);
        Some(GameTime::from_millis(state.at))
    }

    /// Stops a running clock at the time it shows (a frozen one stays as it is); returns that time.
    pub fn freeze(&self) -> GameTime {
        let mut state = self.state();
        if !state.frozen {
            state.at = self.running(state.offset);
            state.frozen = true;
        }
        GameTime::from_millis(state.at)
    }

    /// Lets a frozen clock run on from the time it shows (a running one stays as it is); returns that time.
    pub fn resume(&self) -> GameTime {
        let mut state = self.state();
        if state.frozen {
            let elapsed = i128::try_from(self.start.elapsed().as_millis()).unwrap_or(i128::MAX);
            state.offset = i128::from(state.at) - elapsed;
            state.frozen = false;
            return GameTime::from_millis(state.at);
        }
        GameTime::from_millis(self.running(state.offset))
    }

    /// How long a shard may sleep, at `now`, before `deadline` is due: `None` when it may sleep until a message comes
    /// (no deadline, or a frozen clock that will not reach it on its own), zero when it is due.
    #[must_use]
    pub fn wait_until(&self, now: GameTime, deadline: Option<GameTime>) -> Option<Duration> {
        let deadline = deadline?;
        if deadline <= now {
            return Some(Duration::ZERO);
        }
        match self.mode() {
            ClockMode::Real => Some(Duration::from_millis(deadline.millis_since(now))),
            ClockMode::Manual => None,
        }
    }
}
