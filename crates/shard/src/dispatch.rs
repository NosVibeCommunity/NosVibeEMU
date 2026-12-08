//! Running system code: each call under `catch_unwind` with its map instance as scope, then the events and requests
//! it left (`docs/spec/world/runtime.md`, "Dispatch" and "Faults").

use crate::message::{FaultReport, Outbound};
use crate::shard::{Shard, State};
use core::any::Any;
use game_api::{Ctx, CtxParts, DisconnectReason, Event};
use packets::entity::EntityRef;
use packets::world::EntityOut;
use std::panic::{AssertUnwindSafe, catch_unwind};
use world::{Audience, Entity, MapInstanceId, Player, PlayerKey};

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
        self.call_seeing(scope, false, f)
    }

    /// [`Shard::call`] for a reconciler of the last commit: its context alone (`previous`) gets the version before the
    /// commit ([`Ctx::previous_view`]); the calls its fault recovery makes do not.
    pub(crate) fn call_seeing<R>(
        &mut self,
        scope: Scope,
        previous: bool,
        f: impl FnOnce(&mut Ctx<'_>) -> R,
    ) -> Result<R, Faulted> {
        let Self { env, state } = self;
        let mark = state.queue.mark();
        state.world.stage_output();
        let State {
            now,
            world,
            rng,
            system_timers,
            timer_edits,
            pins,
            reconciling,
            queue,
            text,
            settled,
            listing,
            ..
        } = state;
        let previous = if previous {
            reconciling.previous.as_deref()
        } else {
            None
        };
        let outcome = catch_unwind(AssertUnwindSafe(|| {
            let mut ctx = Ctx::new(CtxParts {
                system: scope.system,
                now: *now,
                content: &env.content,
                previous,
                reader: env.registry.reader(scope.system),
                read_log: env.read_log.as_deref(),
                world,
                rng,
                timers: system_timers,
                edits: timer_edits,
                pins,
                queue,
                text,
                settled,
                // For this call only: what its fault recovery runs lists to each joiner again.
                listing: listing.take(),
                registry: &env.registry,
            });
            f(&mut ctx)
        }));
        match outcome {
            Ok(value) => {
                self.state.timer_edits.commit(&mut self.state.system_timers);
                self.state.pins.commit();
                self.state.world.commit_output();
                Ok(value)
            }
            Err(payload) => {
                self.state.queue.rollback(mark);
                self.state.timer_edits.rollback(&mut self.state.system_timers);
                self.state.pins.rollback();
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
        // What the realm's directory keeps changed (D154: levels, class, options).
        if let Event::LevelChanged { player }
        | Event::ClassChanged { player }
        | Event::OptionChanged { player }
        | Event::FamilyChanged { player } = event
        {
            self.report_presence(player, false);
        }
        let instance = match event {
            Event::LeftMap { from, .. } => Some(from.instance),
            Event::EnteredWorld { player }
            | Event::JoinedMap { player }
            | Event::LeavingWorld { player }
            | Event::Equipped { player, .. }
            | Event::TakenOff { player, .. }
            | Event::ItemChanged { player, .. }
            | Event::TattooChanged { player }
            | Event::LevelChanged { player }
            | Event::Revived { player }
            | Event::SkillsChanged { player }
            | Event::Transformed { player }
            | Event::TurnedBack { player }
            | Event::TurnBackRequested { player }
            | Event::CompanionChanged { player, .. }
            | Event::CompanionProgressed { player, .. }
            | Event::PartnerGearChanged { player, .. }
            | Event::VisibilityChanged { player, .. }
            | Event::ClassChanged { player }
            | Event::PocketSlotChanged { player, .. }
            | Event::SkillsTaught { player }
            | Event::OptionChanged { player }
            | Event::GroupSharingRequested { player, .. }
            | Event::FamilyChanged { player }
            | Event::Upgraded { player, .. } => self.state.world.player(player).and_then(Player::instance),
            Event::NpcTalked { npc, .. } => Some(npc.instance()),
            Event::Linked { instance, .. } | Event::InstanceOpened { instance } => Some(instance),
            Event::MonsterAttacks { monster, .. } | Event::DespawnMonster { monster, .. } => Some(monster.instance()),
            Event::MateJoined { mate } | Event::MateAttacks { mate, .. } => Some(mate.instance()),
            Event::Damaged { target, .. }
            | Event::Died { entity: target, .. }
            | Event::HealRequested { target, .. }
            | Event::DamageRequested { target, .. }
            | Event::CardApplied { target, .. }
            | Event::CardEndRequested { target, .. }
            | Event::BuffsChanged { entity: target } => match target {
                Entity::Player(player) => self.state.world.player(player).and_then(Player::instance),
                Entity::Monster(key) => Some(key.instance()),
                Entity::Npc(key) => Some(key.instance()),
                Entity::Ground(key) => Some(key.instance()),
                Entity::Mate(key) => Some(key.instance()),
            },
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

    /// Runs what the handlers of a message queued — events, then requests, in order — until nothing is left; then
    /// sends the save of every answer held meanwhile (D141): it holds every change the action and what followed it
    /// made.
    pub(crate) fn settle(&mut self) {
        for _ in 0..SETTLE_BUDGET {
            if let Some(event) = self.state.queue.pop_event() {
                let _ = self.raise(event);
            } else if let Some(request) = self.state.queue.pop_request() {
                self.perform(request);
            } else {
                self.save_holds();
                return;
            }
        }
        if self.state.queue.is_empty() {
            // The last of the budget settled the last of the work: no overrun.
            self.save_holds();
            return;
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
        self.save_holds();
    }

    /// Contains a fault: reports it and, when it had a map instance, drops the instance and moves its players to a
    /// fresh instance of the safe place (with the map join sequence), opened for them alone: the players already on
    /// the safe map's own instance never share a failure of the recovery. A fault while moving players to safety
    /// (the fresh instance failed) disconnects the evacuees instead, so recovery always ends. The players of the
    /// instance's linked instance saw the evacuees: they get their `out` first.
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
        self.depart_across_the_link(instance);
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
        let safe = self.env.view().world().safe();
        let staging = self.state.world.open_instance(channel, safe.map, self.state.now);
        self.state.recovering += 1;
        // Its monsters and NPCs, as any instance opened; a fault there drops it, and the evacuees are disconnected.
        let _ = self.raise(Event::InstanceOpened { instance: staging });
        for player in evicted {
            if self.state.world.instance(staging).is_some() {
                let _ = self.join_instance(player, staging, safe.cell, crate::sequence::Cooldown::Restart);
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

impl Shard {
    /// Tells the players of `instance`'s linked instance that each player of `instance` they see left (`out`), before
    /// the instance is dropped: nobody stays drawn on the twin map after a fault moved the players away
    /// (`docs/spec/world/visibility.md` §3; council B R3). While a commit's link reconcile waits, the link is the one
    /// the clients still draw (`World::hold_links`). An invisible game master was never shown there. Engine code, so
    /// no system runs during the recovery.
    fn depart_across_the_link(&mut self, instance: MapInstanceId) {
        let Some(heard) = self.state.world.linked_instance(&self.env.content, instance) else {
            return;
        };
        self.tell_all_out(instance, heard);
    }

    /// Tells the players of `heard` that each player of `instance` left (`out`), but an invisible game master.
    pub(crate) fn tell_all_out(&mut self, instance: MapInstanceId, heard: MapInstanceId) {
        let count = self.state.world.instance(instance).map_or(0, |map| map.players().len());
        for index in 0..count {
            let Some(&player) = self
                .state
                .world
                .instance(instance)
                .and_then(|map| map.players().get(index))
            else {
                continue;
            };
            self.tell_out(heard, player);
        }
    }

    /// Sends `instance`'s players the `out` of `player`, unless it is an invisible game master (never shown).
    fn tell_out(&mut self, instance: MapInstanceId, player: PlayerKey) {
        let Some(character) = self
            .state
            .world
            .player(player)
            .filter(|p| !p.flags.invisible)
            .map(Player::character)
        else {
            return;
        };
        let out = EntityOut {
            entity: EntityRef::player(character),
        };
        let State { world, text, .. } = &mut self.state;
        text.clear();
        proto::encode_into(&out, text);
        world.broadcast(&self.env.content, Audience::Instance(instance), text);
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
