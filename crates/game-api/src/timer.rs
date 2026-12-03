//! [`SystemTimer`]: a timer a system schedules.

use crate::ctx::Ctx;
use world::{MapInstanceId, PlayerKey, TimerKey, Timers};

/// What a timer is about. When it fires, a target that no longer exists is still passed: the handler checks it (a
/// player key of a player who left misses in the world).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TimerTarget {
    /// A player.
    Player(PlayerKey),
    /// A map instance.
    Instance(MapInstanceId),
    /// Nothing in particular.
    Shard,
}

/// The function a timer runs: the target and the number it was scheduled with.
pub type TimerHandler = for<'s> fn(&mut Ctx<'s>, TimerTarget, u64);

/// A timer of a system: the function to run, its target and a number for the handler's own use.
#[derive(Clone, Copy, Debug)]
pub struct SystemTimer {
    /// What runs.
    pub handler: TimerHandler,
    /// What it is about.
    pub target: TimerTarget,
    /// For the handler.
    pub data: u64,
}

impl SystemTimer {
    /// The map instance the timer belongs to, for fault containment (`None`: no instance, or the target is gone).
    #[must_use]
    pub fn instance(&self, world: &world::World) -> Option<MapInstanceId> {
        match self.target {
            TimerTarget::Player(player) => world.player(player).and_then(world::Player::instance),
            TimerTarget::Instance(instance) => Some(instance),
            TimerTarget::Shard => None,
        }
    }
}

/// A system timer as the engine holds it: the timer and the system that scheduled it, so that a fault in its handler
/// is reported under that system's name ([`crate::Ctx::schedule`] fills it in).
#[derive(Clone, Copy, Debug)]
pub struct Scheduled {
    /// The system whose handler scheduled it.
    pub system: &'static str,
    /// The timer.
    pub timer: SystemTimer,
}

/// The changes one call of system code made to the systems' timers, held back until the call returns: the engine
/// keeps them when it succeeds ([`TimerEdits::commit`]) and undoes them when it panics ([`TimerEdits::rollback`]), so a
/// failed handler leaves the timers as they were (`docs/spec/world/runtime.md`, "Faults").
///
/// A timer scheduled is in the queue at once (its key is valid); a cancellation waits for the commit. No timer fires
/// during a call, so the difference never shows. Warm, it allocates nothing.
#[derive(Debug, Default)]
pub struct TimerEdits {
    scheduled: Vec<TimerKey>,
    cancelled: Vec<TimerKey>,
}

impl TimerEdits {
    /// No edits.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            scheduled: Vec::new(),
            cancelled: Vec::new(),
        }
    }

    pub(crate) fn scheduled(&mut self, key: TimerKey) {
        self.scheduled.push(key);
    }

    /// Records the cancellation of `key` if it is still scheduled and not cancelled yet in this call; whether it was.
    pub(crate) fn cancel(&mut self, timers: &Timers<Scheduled>, key: TimerKey) -> bool {
        if !timers.contains(key) || self.cancelled.contains(&key) {
            return false;
        }
        self.cancelled.push(key);
        true
    }

    /// The call succeeded: its cancellations take effect.
    pub fn commit(&mut self, timers: &mut Timers<Scheduled>) {
        for key in self.cancelled.drain(..) {
            timers.cancel(key);
        }
        self.scheduled.clear();
    }

    /// The call failed: the timers it scheduled are cancelled, the ones it cancelled stay.
    pub fn rollback(&mut self, timers: &mut Timers<Scheduled>) {
        for key in self.scheduled.drain(..) {
            timers.cancel(key);
        }
        self.cancelled.clear();
    }
}
