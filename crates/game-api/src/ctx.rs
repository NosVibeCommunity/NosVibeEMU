//! [`Ctx`]: what a handler sees while it runs.

use crate::event::Event;
use crate::request::Request;
use crate::timer::SystemTimer;
use content::Content;
use proto::Packet;
use std::collections::VecDeque;
use world::{Audience, GameTime, Player, PlayerKey, Rng, TimerKey, Timers, World};

/// What a handler sees while it runs: the time of the step, the content version, the shard's world and generator,
/// and the ways to act on what is not its own (packets, events, requests to the engine, timers).
///
/// Everything a handler does goes through it, so a run is a function of the shard's messages, its time and its seed
/// (`AGENTS.md` §1.6). The engine builds one per dispatch ([`Ctx::new`]); systems never build one.
#[derive(Debug)]
pub struct Ctx<'s> {
    now: GameTime,
    content: &'s Content,
    world: &'s mut World,
    rng: &'s mut Rng,
    timers: &'s mut Timers<SystemTimer>,
    queue: &'s mut Queue,
    text: &'s mut String,
}

/// The parts the engine lends a [`Ctx`].
#[derive(Debug)]
pub struct CtxParts<'s> {
    /// The time of the step.
    pub now: GameTime,
    /// The content version of the step.
    pub content: &'s Content,
    /// The shard's world.
    pub world: &'s mut World,
    /// The shard's generator.
    pub rng: &'s mut Rng,
    /// The systems' timers.
    pub timers: &'s mut Timers<SystemTimer>,
    /// Where events and requests wait for the engine.
    pub queue: &'s mut Queue,
    /// Scratch space for a packet's text, kept by the engine so that writing a packet allocates nothing once warm.
    pub text: &'s mut String,
}

impl<'s> Ctx<'s> {
    /// The context of one dispatch. For the engine.
    #[must_use]
    pub fn new(parts: CtxParts<'s>) -> Self {
        let CtxParts {
            now,
            content,
            world,
            rng,
            timers,
            queue,
            text,
        } = parts;
        Self {
            now,
            content,
            world,
            rng,
            timers,
            queue,
            text,
        }
    }

    /// The time of the step.
    #[must_use]
    pub const fn now(&self) -> GameTime {
        self.now
    }

    /// The content version of the step. Read definitions here every time (live state keeps their IDs only).
    #[must_use]
    pub const fn content(&self) -> &'s Content {
        self.content
    }

    /// The shard's world.
    #[must_use]
    pub fn world(&self) -> &World {
        self.world
    }

    /// The shard's world, to change. Map changes, saves and disconnects are not done here but requested
    /// ([`Ctx::request`]): other systems take part in them.
    pub fn world_mut(&mut self) -> &mut World {
        self.world
    }

    /// The shard's seeded generator: the only source of randomness.
    pub fn rng(&mut self) -> &mut Rng {
        self.rng
    }

    /// A player.
    #[must_use]
    pub fn player(&self, key: PlayerKey) -> Option<&Player> {
        self.world.player(key)
    }

    /// Sends a packet to one player.
    pub fn send<'p, P: Packet<'p>>(&mut self, to: PlayerKey, packet: &P) {
        self.text.clear();
        proto::encode_into(packet, self.text);
        self.world.send(to, self.text);
    }

    /// Sends a packet to an audience, written and packed once per codepage present in it.
    pub fn broadcast<'p, P: Packet<'p>>(&mut self, audience: Audience, packet: &P) {
        self.text.clear();
        proto::encode_into(packet, self.text);
        self.world.broadcast(audience, self.text);
    }

    /// Sends a packet that borrows from the world (a player's name, ...) to one player: `build` reads the world and
    /// writes at most one packet into the [`Outgoing`] it is given; nothing is sent when it writes none. No copy of
    /// what the packet borrows is made.
    pub fn send_with(&mut self, to: PlayerKey, build: impl FnOnce(&World, &mut Outgoing<'_>)) {
        self.text.clear();
        build(self.world, &mut Outgoing { text: self.text });
        if !self.text.is_empty() {
            self.world.send(to, self.text);
        }
    }

    /// Sends a packet that borrows from the world to an audience ([`Ctx::send_with`], [`Ctx::broadcast`]).
    pub fn broadcast_with(&mut self, audience: Audience, build: impl FnOnce(&World, &mut Outgoing<'_>)) {
        self.text.clear();
        build(self.world, &mut Outgoing { text: self.text });
        if !self.text.is_empty() {
            self.world.broadcast(audience, self.text);
        }
    }

    /// Sends a packet given as text to one player (for tests and replays; systems send typed packets).
    pub fn send_text(&mut self, to: PlayerKey, text: &str) {
        self.world.send(to, text);
    }

    /// Sends a packet given as text to an audience.
    pub fn broadcast_text(&mut self, audience: Audience, text: &str) {
        self.world.broadcast(audience, text);
    }

    /// Emits an event: its subscribers run after the current handler returns.
    pub fn emit(&mut self, event: Event) {
        self.queue.events.push_back(event);
    }

    /// Asks the engine for something only it does (a map change, a save, a disconnect, a channel move); it runs after
    /// the current handler returns, in the order requested.
    pub fn request(&mut self, request: Request) {
        self.queue.requests.push_back(request);
    }

    /// Runs `timer` `delay_ms` milliseconds from now.
    pub fn schedule(&mut self, delay_ms: u64, timer: SystemTimer) -> TimerKey {
        self.timers.schedule(self.now.plus_millis(delay_ms), timer)
    }

    /// Cancels a timer that has not fired; whether it was still scheduled.
    pub fn cancel(&mut self, key: TimerKey) -> bool {
        self.timers.cancel(key).is_some()
    }
}

/// Where [`Ctx::send_with`] and [`Ctx::broadcast_with`] take the packet to send: the engine's scratch text.
#[derive(Debug)]
pub struct Outgoing<'t> {
    text: &'t mut String,
}

impl Outgoing<'_> {
    /// Writes the packet to send, replacing one written before.
    pub fn packet<'p, P: Packet<'p>>(&mut self, packet: &P) {
        self.text.clear();
        proto::encode_into(packet, self.text);
    }
}

/// Events and requests waiting for the engine, in the order they were made. The engine owns one and drains it after
/// every handler; it keeps its capacity, so a warm shard allocates nothing here.
#[derive(Debug, Default)]
pub struct Queue {
    events: VecDeque<Event>,
    requests: VecDeque<Request>,
}

impl Queue {
    /// An empty queue.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// The next emitted event.
    pub fn pop_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// The next request.
    pub fn pop_request(&mut self) -> Option<Request> {
        self.requests.pop_front()
    }

    /// Whether nothing waits.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.events.is_empty() && self.requests.is_empty()
    }

    /// Drops everything waiting.
    pub fn clear(&mut self) {
        self.events.clear();
        self.requests.clear();
    }

    /// Where the queue stands, to drop what one handler adds if it fails ([`Queue::rollback`]).
    #[must_use]
    pub fn mark(&self) -> QueueMark {
        QueueMark {
            events: self.events.len(),
            requests: self.requests.len(),
        }
    }

    /// Drops what was added since `mark` (nothing was taken out in between).
    pub fn rollback(&mut self, mark: QueueMark) {
        self.events.truncate(mark.events);
        self.requests.truncate(mark.requests);
    }
}

/// A position in a [`Queue`] ([`Queue::mark`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct QueueMark {
    events: usize,
    requests: usize,
}
