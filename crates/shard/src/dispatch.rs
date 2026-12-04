//! Running system code: each call under `catch_unwind` with its map instance as scope, then the events and requests
//! it left (`docs/spec/world/runtime.md`, "Dispatch" and "Faults").

use crate::message::{FaultReport, Outbound};
use crate::shard::{Shard, State};
use core::any::Any;
use game_api::{Ctx, CtxParts, DisconnectReason, Event};
use std::panic::{AssertUnwindSafe, catch_unwind};
use world::{MapInstanceId, Player};

/// Where a call runs: whose code, doing what, and the map instance a panic poisons.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Scope {
    pub(crate) system: &'static str,
    pub(crate) during: &'static str,
    pub(crate) instance: Option<MapInstanceId>,
}

impl Scope {
    pub(crate) const fn instance(system: &'static str, during: &'static str, instance: MapInstanceId) -> Self {
        Self {
            system,
            during,
            instance: Some(instance),
        }
    }
}

/// A call panicked; the fault was contained and reported.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Faulted;

/// The most events and requests one message may cause: beyond it, systems are feeding each other in a loop. The rest
/// is dropped and reported as a fault.
const SETTLE_BUDGET: u32 = 4096;

/// The name of the shard's own code in fault reports.
pub(crate) const ENGINE: &str = game_api::ENGINE;

impl Shard {
    /// Runs `f` with a [`Ctx`]. Everything the call does through it is staged: events and requests, timers scheduled
    /// and cancelled, output. On success it stands; on a panic all of it is dropped and the fault is contained: the
    /// scope's map instance is dropped and its players are moved to the safe place.
    pub(crate) fn call<R>(&mut self, scope: Scope, f: impl FnOnce(&mut Ctx<'_>) -> R) -> Result<R, Faulted> {
        let Self { env, state } = self;
        let mark = state.queue.mark();
        state.world.stage_output();
        let State {
            now,
            world,
            rng,
            system_timers,
            timer_edits,
            queue,
            text,
            settled,
            ..
        } = state;
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let mut ctx = Ctx::new(CtxParts {
                system: scope.system,
                now: *now,
                content: &env.content,
                world,
                rng,
                timers: system_timers,
                edits: timer_edits,
                queue,
                text,
                settled,
            });
            f(&mut ctx)
        }));
        match outcome {
            Ok(value) => {
                self.state.timer_edits.commit(&mut self.state.system_timers);
                self.state.world.commit_output();
                Ok(value)
            }
            Err(payload) => {
                self.state.queue.rollback(mark);
                self.state.timer_edits.rollback(&mut self.state.system_timers);
                self.state.world.rollback_output();
                self.fault(scope, payload.as_ref());
                Err(Faulted)
            }
        }
    }

    /// Runs the subscribers of `event`, in registration order. Stops at a fault: the players the event is about may
    /// have been moved, so the rest would run on a stale event.
    pub(crate) fn raise(&mut self, event: Event) -> Result<(), Faulted> {
        let kind = event.kind();
        let instance = match event {
            Event::LeftMap { from, .. } => Some(from.instance),
            Event::EnteredWorld { player } | Event::JoinedMap { player } | Event::LeavingWorld { player } => {
                self.state.world.player(player).and_then(Player::instance)
            }
        };
        for index in 0..self.env.registry.subscribers(kind).len() {
            let Some(&subscriber) = self.env.registry.subscribers(kind).get(index) else {
                break;
            };
            let scope = Scope {
                system: subscriber.system,
                during: "event",
                instance,
            };
            self.call(scope, |ctx| (subscriber.function)(ctx, &event))?;
        }
        Ok(())
    }

    /// Runs what the handlers of a message queued — events, then requests, in order — until nothing is left.
    pub(crate) fn settle(&mut self) {
        for _ in 0..SETTLE_BUDGET {
            if let Some(event) = self.state.queue.pop_event() {
                let _ = self.raise(event);
            } else if let Some(request) = self.state.queue.pop_request() {
                self.perform(request);
            } else {
                return;
            }
        }
        if self.state.queue.is_empty() {
            return; // The last of the budget settled the last of the work: no overrun.
        }
        self.state.queue.clear();
        self.state.stats.faults += 1;
        self.state.outbound.push(Outbound::Fault(FaultReport {
            system: ENGINE,
            during: "settle",
            message: format!("more than {SETTLE_BUDGET} events and requests from one message; the rest was dropped"),
            instance: None,
            players: 0,
        }));
    }

    /// Contains a fault: reports it and, when it had a map instance, drops the instance and moves its players to a
    /// fresh instance of the safe place (with the map join sequence), opened for them alone: the players already on
    /// the safe map's own instance never share a failure of the recovery. A fault while moving players to safety
    /// (the fresh instance failed) disconnects the evacuees instead, so recovery always ends.
    fn fault(&mut self, scope: Scope, payload: &(dyn Any + Send)) {
        self.state.stats.faults += 1;
        let mut report = FaultReport {
            system: scope.system,
            during: scope.during,
            message: panic_message(payload),
            instance: None,
            players: 0,
        };
        let Some(instance) = scope.instance else {
            self.state.outbound.push(Outbound::Fault(report));
            return;
        };
        let channel = self.state.world.instance(instance).map(|dropped| {
            report.instance = Some((dropped.map(), dropped.channel()));
            dropped.channel()
        });
        let mut evicted = Vec::new();
        self.state.world.evict_instance(instance, &mut evicted);
        report.players = evicted.len();
        self.state.outbound.push(Outbound::Fault(report));

        let Some(channel) = channel.filter(|_| self.state.recovering == 0) else {
            // The staging instance itself failed: only the evacuees stood on it.
            for player in evicted {
                self.disconnect(player, DisconnectReason::Fault);
            }
            return;
        };
        if evicted.is_empty() {
            return;
        }
        let safe = self.env.content.world().safe();
        let staging = self.state.world.open_instance(channel, safe.map, self.state.now);
        self.state.recovering += 1;
        for player in evicted {
            if self.state.world.instance(staging).is_some() {
                let _ = self.join_instance(player, staging, safe.cell);
            } else {
                // An evacuee before broke it: the rest are not sent into a failed instance.
                self.disconnect(player, DisconnectReason::Fault);
            }
        }
        self.state.recovering -= 1;
        if self
            .state
            .world
            .instance(staging)
            .is_some_and(|map| map.players().is_empty())
        {
            self.state.world.wind_down(staging, 0);
        }
    }
}

/// The message of a panic: its `&str` or `String` payload.
fn panic_message(payload: &(dyn Any + Send)) -> String {
    if let Some(message) = payload.downcast_ref::<&str>() {
        (*message).to_owned()
    } else if let Some(message) = payload.downcast_ref::<String>() {
        message.clone()
    } else {
        "a panic without a message".to_owned()
    }
}
