//! A shard thread: runs one [`Shard`] on the real (or manual) clock, feeds it its inbox, and carries out what it asks
//! (`docs/spec/world/saves.md` §2, the shard loop of `docs/plan/phase-2.md`).
//!
//! ```text
//! loop:
//!   wait for a message, at most until the shard's next deadline (no polling floor)
//!   handle it and up to MESSAGE_BUDGET more that are already waiting, each followed by what it asked of the host
//!   run due timers, tick active maps
//!   flush the output to the connections' queues, then carry out the rest of what the step asked
//! ```

use crate::clock::Clock;
use crate::convert;
use crate::hub::{Hub, ShardState, Take};
use crate::saves::{SaveAnswer, SaveJob, SaveOutcome};
use content::CellPos;
use game_api::CommandError;
use ids::{AccountId, ChannelId, CharacterId, CharacterSlot, MapId};
use lobby::{ExitCompletion, InboundBatch, InboundReceiver, SessionHandle};
use net::Outbox;
use packets::channel::{ChannelMove, ChannelTravel, Travel};
use persistence::{Character, CharacterStats};
use proto::Region;
use shard::{CommandCaller, CommandId, Inbound, Outbound, PacketBatch, PacketQueues, Shard, ShardStats};
use std::collections::HashMap;
use std::net::SocketAddrV4;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use tokio::sync::oneshot;
use world::{GameTime, Role, SessionId};

/// The most inbox messages one step handles before timers, ticks and the flush: a flood of messages cannot starve
/// the timers or hold the output back.
pub(crate) const MESSAGE_BUDGET: usize = 1024;

/// A message to a shard thread: the shard's own inbox messages, and what only the host knows about.
#[derive(Debug)]
pub(crate) enum Envelope {
    /// A character enters (the gate made its session).
    Enter(Box<Entering>),
    /// A message for the shard as it is (packets arrived, the stop).
    Message(Inbound),
    /// The session's connection ended; `done` completes once its final save is durable.
    Exit { session: SessionId, done: ExitCompletion },
    /// The save worker answered.
    Saved(SaveAnswer),
    /// A command, answered on `reply`.
    Command {
        name: Box<str>,
        args: Box<str>,
        caller: CommandCaller,
        reply: oneshot::Sender<Result<String, CommandError>>,
    },
    /// A view of the shard, answered on the sender.
    Inspect(oneshot::Sender<ShardView>),
    /// The manual clock moved to this time: run what became due by then. Wakes are handled in inbox order, each at
    /// its own time, so a message queued between two advances sees the first and not the second.
    Wake(GameTime),
    /// The runtime stops: end the thread.
    Halt,
}

/// A character entering, with the host's end of its session.
#[derive(Debug)]
pub(crate) struct Entering {
    pub(crate) session: SessionId,
    pub(crate) account: AccountId,
    pub(crate) role: Role,
    /// The character as the lobby read it at `select`.
    pub(crate) character: Character,
    pub(crate) channel: ChannelId,
    pub(crate) region: Region,
    pub(crate) outbox: Outbox,
    pub(crate) inbound: InboundReceiver,
    /// The lobby's session, for a channel move.
    pub(crate) handle: SessionHandle,
}

/// A player of a shard, as an inspection shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerView {
    /// Its session.
    pub session: SessionId,
    /// Its account.
    pub account: AccountId,
    /// Its character.
    pub character: CharacterId,
    /// The character's name.
    pub name: Box<str>,
    /// Its channel.
    pub channel: ChannelId,
    /// Where it stands, if it stands on a map.
    pub position: Option<(MapId, CellPos)>,
    /// The version of its last save sent, and whether it changed since.
    pub save: world::SaveState,
}

/// What a shard holds, for inspection (tests, later the commands of task 2.10).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ShardView {
    /// The shard's index.
    pub index: usize,
    /// The channels it owns.
    pub channels: Vec<ChannelId>,
    /// Its players.
    pub players: Vec<PlayerView>,
    /// Its map instances.
    pub instances: usize,
    /// Its counters.
    pub stats: ShardStats,
    /// Its time.
    pub now: GameTime,
}

/// Where a session is in its life on the shard thread.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    /// The character is (or is being put) in the world.
    InWorld,
    /// The shard let go of the character; its final save, if any, is not answered yet.
    Left { final_save: Option<u64> },
}

/// A channel move the shard asked for, on its way (`docs/spec/world/channels.md` §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Moving {
    /// None.
    No,
    /// The move waits for the answer to this save; a save not written cancels it.
    AfterSave { channel: ChannelId, version: u64 },
    /// The lobby granted it: `mz` and `it` go out after this step's flush, then the connection closes.
    Granted { address: SocketAddrV4 },
}

/// The host's record of a session on its shard.
#[derive(Debug)]
struct Held {
    character: CharacterId,
    /// The character's account and slot (where the save worker reads it again).
    account: AccountId,
    slot: CharacterSlot,
    entered: CharacterStats,
    outbox: Outbox,
    phase: Phase,
    /// The lobby's completion of the exit, once the connection ended.
    done: Option<ExitCompletion>,
    /// The final save failed for good: the exit completes as unsaved, so a granted channel move is cancelled (D22).
    unsaved: bool,
    /// The lobby's session, for a channel move.
    handle: SessionHandle,
    moving: Moving,
}

/// The sessions' inbound queues (the lobby's), as the shard reads them.
#[derive(Debug, Default)]
struct HostQueues {
    receivers: HashMap<SessionId, InboundReceiver>,
    /// Sessions disconnected in this step: nothing more is read from their inbound queues, which close with their
    /// output queues after the step's flush (`docs/spec/world/saves.md` §3). Closing the inbound queue earlier would
    /// let the lobby see the world's end (`WorldLink::is_closed`) and close the connection before the step's last
    /// notice is in its output queue.
    closing: Vec<SessionId>,
    /// The batch the queues swap with: warm, so a busy session allocates nothing per packet (D30).
    scratch: InboundBatch,
}

impl PacketQueues for HostQueues {
    fn take(&mut self, session: SessionId, batch: &mut PacketBatch) {
        if self.closing.contains(&session) {
            // Lines after the disconnect are dropped with the queue.
            return;
        }
        let Some(receiver) = self.receivers.get(&session) else {
            return;
        };
        receiver.drain(&mut self.scratch);
        // The lobby's batch and the shard's are two types (neither crate may depend on the other): one copy of the
        // text, into buffers both sides keep warm.
        for line in self.scratch.lines() {
            batch.push(line);
        }
    }
}

impl HostQueues {
    fn close(&mut self, session: SessionId) {
        if let Some(receiver) = self.receivers.remove(&session) {
            receiver.close();
        }
    }
}

/// One shard thread.
pub(crate) struct ShardHost {
    index: usize,
    shard: Shard,
    inbox: Receiver<Envelope>,
    clock: Arc<Clock>,
    hub: Arc<Hub>,
    sessions: HashMap<SessionId, Held>,
    /// The session of each character the shard holds (or is putting in the world).
    in_world: HashMap<CharacterId, SessionId>,
    queues: HostQueues,
    replies: HashMap<CommandId, oneshot::Sender<Result<String, CommandError>>>,
    next_command: u64,
    /// What the shard asked of the host, taken out to be carried out (kept warm).
    outbound: Vec<Outbound>,
    /// On the manual clock, the time of the last wake handled: the time of everything that follows it in the inbox.
    manual_now: GameTime,
    /// A panic escaped the shard core: the shard's state cannot be trusted any more.
    poisoned: bool,
    halted: bool,
}

impl ShardHost {
    pub(crate) fn new(index: usize, shard: Shard, inbox: Receiver<Envelope>, clock: Arc<Clock>, hub: Arc<Hub>) -> Self {
        Self {
            index,
            shard,
            inbox,
            clock,
            hub,
            sessions: HashMap::new(),
            in_world: HashMap::new(),
            queues: HostQueues::default(),
            replies: HashMap::new(),
            next_command: 1,
            outbound: Vec::new(),
            manual_now: GameTime::ZERO,
            poisoned: false,
            halted: false,
        }
    }

    /// The time of what the thread handles now: the clock's on the real clock (`step`, read once per step), the last
    /// wake's on the manual clock.
    fn time(&self, step: GameTime) -> GameTime {
        match self.clock.mode() {
            crate::config::ClockMode::Real => step,
            crate::config::ClockMode::Manual => self.manual_now,
        }
    }

    /// The thread's loop, until [`Envelope::Halt`] (or every sender is gone).
    pub(crate) fn run(mut self) {
        tracing::debug!(shard = self.index, channels = ?self.shard.config().channels, "shard started");
        while !self.halted {
            let now = self.time(self.clock.now());
            let deadline = if self.poisoned {
                None
            } else {
                self.shard.next_deadline()
            };
            let first = match self.clock.wait_until(now, deadline) {
                None => match self.inbox.recv() {
                    Ok(envelope) => Some(envelope),
                    Err(_) => break,
                },
                Some(wait) => match self.inbox.recv_timeout(wait) {
                    Ok(envelope) => Some(envelope),
                    Err(RecvTimeoutError::Timeout) => None,
                    Err(RecvTimeoutError::Disconnected) => break,
                },
            };
            let step = self.clock.now();
            if let Some(envelope) = first {
                self.envelope(envelope, self.time(step));
            }
            for _ in 1..MESSAGE_BUDGET {
                if self.halted {
                    break;
                }
                match self.inbox.try_recv() {
                    Ok(envelope) => self.envelope(envelope, self.time(step)),
                    Err(_) => break,
                }
            }
            if !self.poisoned && !self.halted {
                self.end_step(self.time(step));
            }
        }
        self.finish();
    }

    /// Timers, ticks, the flush, and what they asked. Nothing more runs once one of them poisoned the shard.
    fn end_step(&mut self, now: GameTime) {
        if !self.guarded("timers", |shard, _| shard.run_due_timers(now))
            || !self.guarded("ticks", |shard, _| shard.tick_active_maps(now))
        {
            return;
        }
        let sessions = &self.sessions;
        let flushed = catch_unwind(AssertUnwindSafe(|| {
            self.shard.flush_output(&mut |flushed| {
                if let Some(held) = sessions.get(&flushed.session) {
                    // A closed queue is a connection that is ending: its exit follows.
                    let _ = held.outbox.push(flushed.bytes);
                }
            });
        }));
        if flushed.is_err() {
            self.poison("flush");
            return;
        }
        self.carry_out();
        // The step's output is in the queues: the connections the step ended may close now, both ways.
        let mut closing = std::mem::take(&mut self.queues.closing);
        for session in closing.drain(..) {
            if let Some(held) = self.sessions.get_mut(&session) {
                if let Moving::Granted { address } = held.moving {
                    held.moving = Moving::No;
                    send_move(&held.outbox, address, held.slot);
                }
                held.outbox.close();
            }
            self.queues.close(session);
        }
        self.queues.closing = closing;
    }

    /// Runs `f` on the shard; a panic that escapes the shard core (the shard contains the panics of system code
    /// itself) poisons the shard. Whether it ran without one.
    fn guarded(&mut self, during: &'static str, f: impl FnOnce(&mut Shard, &mut HostQueues)) -> bool {
        if self.poisoned {
            return false;
        }
        let ran = catch_unwind(AssertUnwindSafe(|| f(&mut self.shard, &mut self.queues))).is_ok();
        if !ran {
            self.poison(during);
        }
        ran
    }

    /// Hands a message to the shard, then carries out what it asked.
    fn handle(&mut self, message: Inbound, now: GameTime) {
        if self.guarded("a message", |shard, queues| shard.handle(message, now, queues)) {
            self.carry_out();
        }
    }

    fn envelope(&mut self, envelope: Envelope, now: GameTime) {
        if matches!(
            envelope,
            Envelope::Enter(_) | Envelope::Command { .. } | Envelope::Inspect(_) | Envelope::Wake(_)
        ) {
            self.hub.taken(self.index);
        }
        if self.poisoned {
            self.envelope_when_poisoned(envelope);
            return;
        }
        match envelope {
            Envelope::Enter(entering) => self.enter(*entering, now),
            Envelope::Message(message) => self.handle(message, now),
            Envelope::Exit { session, done } => self.exit(session, done, now),
            Envelope::Saved(answer) => self.saved(answer, now),
            Envelope::Command {
                name,
                args,
                caller,
                reply,
            } => {
                let id = CommandId(self.next_command);
                self.next_command += 1;
                self.replies.insert(id, reply);
                self.handle(Inbound::Command { id, name, args, caller }, now);
            }
            Envelope::Inspect(reply) => {
                let _ = reply.send(self.view());
            }
            // What became due by the wake's time runs now, before the messages queued after the wake (an inspection
            // sees it done) and not before those queued ahead of a later wake.
            Envelope::Wake(at) => {
                self.manual_now = self.manual_now.max(at);
                if !self.halted {
                    self.end_step(self.manual_now);
                }
            }
            Envelope::Halt => self.halted = true,
        }
    }

    fn enter(&mut self, entering: Entering, now: GameTime) {
        let Entering {
            session,
            account,
            role,
            character: mut stored,
            channel,
            region,
            outbox,
            inbound,
            handle,
        } = entering;
        let character = stored.id;
        if self.shard.is_stopped() {
            // The stop overtook the entry (the gate saw the shard running): nothing will ever save or remove the
            // character here, so the session is let go at once, before it took anything over. Its connection ends
            // and its exit completes at once.
            tracing::warn!(shard = self.index, %session, %character, "the shard stopped: the character is refused");
            outbox.close();
            inbound.close();
            return;
        }
        let Some(save_floor) = self.take_over(session, &mut stored, now) else {
            // Its final state exists only on the busy shard that holds it: the client signs in again once that shard
            // handled the older session's exit.
            outbox.close();
            inbound.close();
            return;
        };
        let record = convert::record(&stored);
        let slot = stored.slot;
        let entered = stored.stats;
        self.in_world.insert(character, session);
        self.queues.receivers.insert(session, inbound);
        self.sessions.insert(
            session,
            Held {
                character,
                account,
                slot,
                entered,
                outbox,
                phase: Phase::InWorld,
                done: None,
                unsaved: false,
                handle,
                moving: Moving::No,
            },
        );
        tracing::info!(shard = self.index, %session, %account, %character, %channel, "character entered the world");
        self.handle(
            Inbound::Enter {
                session,
                account,
                role,
                character: record,
                save_floor,
                channel,
                region,
            },
            now,
        );
    }

    /// The shard takes the character of an entry (`docs/spec/world/saves.md` §5): a session that still holds it (its
    /// connection ended, its final save still waits or retries, and the lobby's bound on leaving lapsed) is
    /// superseded, here at once when it is on this shard; the new session claims the character with the save worker,
    /// which drops the older session's waiting snapshot and hands over the newest state it knows. Done on the thread
    /// that takes the entry, so an entry refused before (the stop, a poisoned shard, a full inbox) takes nothing from
    /// the older session. An older session still in the world on another shard that runs keeps the character: its
    /// final state exists only there, and the entry is refused (`None`). Otherwise returns the save floor: this
    /// session's versions start above every version the worker took.
    fn take_over(&mut self, session: SessionId, stored: &mut Character, now: GameTime) -> Option<u64> {
        let character = stored.id;
        match self.hub.take(character, session, self.index) {
            Take::Free => {}
            Take::Held {
                session: previous,
                shard,
            } => {
                tracing::warn!(%character, old = %previous, new = %session, shard,
                    "the character is still in the world on a busy shard whose exit is not handled yet: refused");
                return None;
            }
            Take::Superseded {
                session: previous,
                shard,
            } if shard == self.index => {
                tracing::warn!(%character, old = %previous, new = %session,
                    "the character is still held by an older session; it is replaced");
                self.supersede(previous, now);
            }
            Take::Superseded {
                session: previous,
                shard,
            } => {
                // That shard no longer runs: the older session's state went with it.
                tracing::warn!(%character, old = %previous, new = %session, shard,
                    "the character is still held by an older session on a shard that no longer runs; it is taken over");
            }
        }
        let claimed = self.hub.saves.claim(character, session, stored.save_version);
        // An older session's save landed after the lobby read the row: the character enters as that save stored it,
        // not as the row was read (`docs/spec/world/saves.md` §4). A save still being written, or the older
        // session's waiting snapshot the claim dropped, hands over its state but not its version: the session keeps
        // the version it read, so it is dirty and writes that state itself (the write in flight may fail).
        if let Some(newer) = claimed.newer {
            tracing::info!(%character, %session, read = stored.save_version, newer = newer.version,
                stored = claimed.newer_stored, "the character was saved after it was read: it enters as saved");
            stored.stats = newer.snapshot.stats;
            if claimed.newer_stored {
                stored.save_version = newer.version;
            }
        }
        // The record keeps the stored version (0 tells the shard the character was never saved, whatever an older
        // session's saves still in flight took); the floor numbers this session's saves above all of them.
        Some(claimed.floor)
    }

    /// A newer session on this shard took the character of `session`: if it still stands in the world, it leaves at
    /// once (its output aborted, its inbound queue closed) and its final save goes to the worker before the claim.
    fn supersede(&mut self, session: SessionId, now: GameTime) {
        let Some(held) = self.sessions.get(&session) else {
            return;
        };
        if held.phase != Phase::InWorld {
            return;
        }
        tracing::warn!(shard = self.index, %session, character = %held.character,
            "a newer session took the character: the old one leaves the world");
        held.outbox.abort();
        self.queues.close(session);
        self.handle(Inbound::Exit { session }, now);
    }

    fn exit(&mut self, session: SessionId, done: ExitCompletion, now: GameTime) {
        let Some(held) = self.sessions.get_mut(&session) else {
            done.complete();
            return;
        };
        held.done = Some(done);
        if held.phase == Phase::InWorld {
            // The connection's end sealed the session's inbound queue (`InboundReceiver::is_sealed`): the lines it
            // accepted before the end (a last `walk`) are handled before the exit, so the final save holds them
            // (`docs/spec/connection/sessions.md` §5). The wake that announced them is ahead of this exit in the
            // inbox already; draining here does not rest on that order. An empty queue costs one lock.
            self.handle(Inbound::Packets { session }, now);
            self.handle(Inbound::Exit { session }, now);
        }
        self.try_finish(session);
    }

    fn saved(&mut self, answer: SaveAnswer, now: GameTime) {
        if self.in_world.get(&answer.character) == Some(&answer.session) {
            let result = match answer.outcome {
                SaveOutcome::Durable | SaveOutcome::Superseded => Ok(answer.stored),
                // Not written: the player is dirty again (its next save is dropped too, and its exit follows).
                SaveOutcome::TakenOver | SaveOutcome::Failed => Err(shard::SaveFailed),
            };
            self.handle(
                Inbound::SaveDone {
                    character: answer.character,
                    version: answer.version,
                    result,
                },
                now,
            );
        }
        if let Some(held) = self.sessions.get_mut(&answer.session)
            && let Moving::AfterSave { channel, version } = held.moving
            && answer.version >= version
        {
            held.moving = Moving::No;
            match answer.outcome {
                SaveOutcome::Durable | SaveOutcome::Superseded => self.grant_move(answer.session, channel),
                SaveOutcome::TakenOver | SaveOutcome::Failed => {
                    tracing::warn!(session = %answer.session, character = %answer.character, %channel, version,
                        outcome = ?answer.outcome, "the save before a channel move was not written: the move is cancelled");
                }
            }
        }
        let Some(held) = self.sessions.get_mut(&answer.session) else {
            return;
        };
        if let Phase::Left {
            final_save: Some(version),
        } = held.phase
            && answer.version >= version
        {
            // A final save that was not written never completes the exit as saved (`docs/spec/world/saves.md` §4).
            match answer.outcome {
                SaveOutcome::Durable | SaveOutcome::Superseded => {}
                SaveOutcome::TakenOver => {
                    tracing::warn!(session = %answer.session, character = %answer.character, version,
                        "a newer session took the character before the final save was written: it was dropped");
                    held.unsaved = true;
                }
                SaveOutcome::Failed => {
                    tracing::error!(session = %answer.session, character = %answer.character, version,
                        "the final save failed: the character's last changes are lost");
                    held.unsaved = true;
                }
            }
            held.phase = Phase::Left { final_save: None };
            self.try_finish(answer.session);
        }
    }

    /// Completes the session's exit once the shard let go of it, its final save is answered and the lobby asked.
    fn try_finish(&mut self, session: SessionId) {
        let finished = self
            .sessions
            .get(&session)
            .is_some_and(|held| held.phase == (Phase::Left { final_save: None }) && held.done.is_some());
        if finished
            && let Some(held) = self.sessions.remove(&session)
            && let Some(done) = held.done
        {
            if held.unsaved {
                done.complete_unsaved();
            } else {
                done.complete();
            }
        }
    }

    /// Carries out what the shard asked since the last call.
    fn carry_out(&mut self) {
        let mut outbound = std::mem::take(&mut self.outbound);
        outbound.extend(self.shard.drain_outbound());
        for message in outbound.drain(..) {
            self.outbound_message(message);
        }
        self.outbound = outbound;
    }

    fn outbound_message(&mut self, message: Outbound) {
        match message {
            Outbound::Save {
                character,
                snapshot,
                version,
            } => {
                let Some(&session) = self.in_world.get(&character) else {
                    tracing::error!(shard = self.index, %character, version, "a save of a character the host does not hold");
                    return;
                };
                let Some(held) = self.sessions.get(&session) else {
                    return;
                };
                self.hub.saves.submit(SaveJob {
                    shard: self.index,
                    session,
                    account: held.account,
                    slot: held.slot,
                    version,
                    snapshot: convert::snapshot(character, &held.entered, snapshot),
                });
            }
            Outbound::Refused { session, reason } => {
                tracing::warn!(shard = self.index, %session, ?reason, "the world refused the character");
                if let Some(held) = self.sessions.get(&session) {
                    held.outbox.close();
                }
                self.let_go(session, None);
            }
            Outbound::Disconnect { session, reason } => {
                tracing::info!(shard = self.index, %session, ?reason, "the world ends the connection");
                // Nothing more is read from it; both its queues close after the step's flush.
                if self.sessions.contains_key(&session) && !self.queues.closing.contains(&session) {
                    self.queues.closing.push(session);
                }
            }
            Outbound::Left {
                session,
                character,
                final_save,
            } => {
                tracing::info!(shard = self.index, %session, %character, ?final_save, "character left the world");
                self.let_go(session, final_save);
            }
            Outbound::ChannelMove {
                session,
                channel,
                after_save,
            } => self.move_channel(session, channel, after_save),
            Outbound::Reply { id, result } => {
                if let Some(reply) = self.replies.remove(&id) {
                    let _ = reply.send(result);
                }
            }
            Outbound::Fault(report) => {
                tracing::error!(shard = self.index, system = report.system, during = report.during,
                    message = %report.message, instance = ?report.instance, players = report.players,
                    "a fault was contained");
            }
            Outbound::Stopped => self.hub.set_state(self.index, ShardState::Stopped),
        }
    }

    /// The shard asks to move a session to `channel` once `after_save` is written (`docs/spec/world/channels.md` §2):
    /// a channel no shard owns or with no address for `mz` refuses the move at once; otherwise it waits for the save.
    fn move_channel(&mut self, session: SessionId, channel: ChannelId, after_save: Option<u64>) {
        let Some(held) = self.sessions.get_mut(&session) else {
            return;
        };
        if held.phase != Phase::InWorld || held.moving != Moving::No || self.queues.closing.contains(&session) {
            tracing::warn!(shard = self.index, %session, %channel, "the session is leaving or moving already: the move is dropped");
            return;
        }
        if self.hub.shard_of(channel).is_none() || self.hub.address(channel).is_none() {
            tracing::warn!(shard = self.index, %session, %channel,
                "no shard owns the channel, or its address is not published: the move is refused");
            return;
        }
        match after_save {
            Some(version) => held.moving = Moving::AfterSave { channel, version },
            None => self.grant_move(session, channel),
        }
    }

    /// The save before a move is written (or there was none): the lobby grants the session a ticket for `channel`, and
    /// the connection ends after this step's output with `mz` and `it`. A target that stopped taking characters, or a
    /// session the lobby no longer has in the world, cancels the move; the player stays.
    fn grant_move(&mut self, session: SessionId, channel: ChannelId) {
        let Some(held) = self.sessions.get_mut(&session) else {
            return;
        };
        if held.phase != Phase::InWorld || self.queues.closing.contains(&session) {
            return;
        }
        let Some(address) = self.hub.address(channel).filter(|_| self.hub.takes_characters(channel)) else {
            tracing::warn!(shard = self.index, %session, %channel, "the channel takes no characters: the move is cancelled");
            return;
        };
        if let Err(error) = held.handle.grant_channel_move(channel) {
            tracing::warn!(shard = self.index, %session, %channel, %error, "the lobby refused the move: it is cancelled");
            return;
        }
        tracing::info!(shard = self.index, %session, character = %held.character, %channel, "the character moves channel");
        held.moving = Moving::Granted { address };
        self.queues.closing.push(session);
    }

    /// The shard let go of a session's character (it left, or was refused): its queue closes, the character's
    /// presence and claim end, and its exit completes once `final_save` is answered.
    fn let_go(&mut self, session: SessionId, final_save: Option<u64>) {
        self.queues.close(session);
        let Some(held) = self.sessions.get_mut(&session) else {
            return;
        };
        held.phase = Phase::Left { final_save };
        let character = held.character;
        if self.in_world.get(&character) == Some(&session) {
            self.in_world.remove(&character);
        }
        self.hub.release(character, session);
        self.try_finish(session);
    }

    fn view(&self) -> ShardView {
        let world = self.shard.world();
        let players = world
            .players()
            .map(|(_, player)| PlayerView {
                session: player.session(),
                account: player.account(),
                character: player.character(),
                name: player.name.clone(),
                channel: player.channel(),
                position: player.location().map(|at| (at.map, at.cell)),
                save: player.save(),
            })
            .collect();
        ShardView {
            index: self.index,
            channels: self.shard.config().channels.clone(),
            players,
            instances: world.instance_count(),
            stats: self.shard.stats(),
            now: self.shard.now(),
        }
    }

    /// A panic escaped the shard core: its state can no longer be trusted. Every connection of the shard ends, every
    /// exit completes (the characters' last changes are lost), and the shard's channels refuse new entries. The other
    /// shards keep running (`docs/spec/world/saves.md` §6).
    fn poison(&mut self, during: &'static str) {
        tracing::error!(
            shard = self.index,
            during,
            players = self.sessions.len(),
            "the shard core panicked: its sessions end and its channels refuse new entries"
        );
        self.poisoned = true;
        self.hub.set_state(self.index, ShardState::Poisoned);
        for (session, held) in self.sessions.drain() {
            held.outbox.abort();
            self.hub.release(held.character, session);
            if let Some(done) = held.done {
                done.complete_unsaved();
            }
        }
        for (_, receiver) in self.queues.receivers.drain() {
            receiver.close();
        }
        self.queues.closing.clear();
        self.in_world.clear();
        self.replies.clear();
    }

    fn envelope_when_poisoned(&mut self, envelope: Envelope) {
        match envelope {
            // Refused before it took anything over: the older session of the character, if any, is left alone.
            Envelope::Enter(entering) => {
                entering.outbox.abort();
                entering.inbound.close();
            }
            // The shard's state was lost with the panic: nothing was saved since the last save.
            Envelope::Exit { done, .. } => done.complete_unsaved(),
            Envelope::Halt => self.halted = true,
            Envelope::Message(_)
            | Envelope::Saved(_)
            | Envelope::Command { .. }
            | Envelope::Inspect(_)
            | Envelope::Wake(_) => {}
        }
    }

    /// The thread ends: exits still waiting for a final save complete now (the stop's deadline passed), so the lobby
    /// does not report them as dropped.
    fn finish(&mut self) {
        let waiting = self.sessions.values().filter(|held| held.done.is_some()).count();
        if waiting > 0 {
            tracing::warn!(
                shard = self.index,
                sessions = waiting,
                "the shard stops before final saves were confirmed"
            );
        }
        for (_, held) in self.sessions.drain() {
            held.outbox.abort();
            if let Some(done) = held.done {
                done.complete_unsaved();
            }
        }
        self.hub.set_state(self.index, ShardState::Ended);
        tracing::debug!(shard = self.index, "shard ended");
    }
}

/// Sends a granted channel move: where to reconnect (`mz`, with the slot the client names in `DAC`), then how to show
/// it (`it 3`, as the reference server's channel change event; `docs/spec/world/channels.md` §2). A closed queue is a
/// connection that ended already: its exit follows, and the move the client never heard of waits until its ticket
/// expires.
fn send_move(outbox: &Outbox, address: SocketAddrV4, slot: CharacterSlot) {
    let ip = address.ip().to_string();
    let mut line = String::new();
    proto::encode_into(
        &ChannelMove {
            address: &ip,
            port: address.port(),
            slot,
        },
        &mut line,
    );
    let _ = outbox.push_channel_packet(line.as_bytes());
    line.clear();
    proto::encode_into(
        &ChannelTravel {
            mode: Travel::ToPortAlveus,
        },
        &mut line,
    );
    let _ = outbox.push_channel_packet(line.as_bytes());
}
