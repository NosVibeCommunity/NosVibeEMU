//! [`SystemTimer`]: a timer a system schedules.

use crate::ctx::Ctx;
use world::{MapInstanceId, PlayerKey};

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
