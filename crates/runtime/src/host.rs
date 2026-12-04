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

use crate::capture::{Capture, Direction};
use crate::clock::Clock;
use crate::convert;
use crate::hub::{Hub, ShardState};
use crate::metrics::StepMetrics;
use crate::saves::{SaveAnswer, SaveJob, SaveOutcome};
use content::CellPos;
use control::GameAnswer;
use game_api::CommandError;
use ids::{AccountId, ChannelId, CharacterId, CharacterSlot, MapId};
use lobby::{ExitCompletion, InboundBatch, InboundReceiver};
use net::Outbox;
use packets::chat::{ChatColor, ChatText, CommandLine, Speech};
use packets::entity::EntityRef;
use persistence::CharacterStats;
use proto::{Codepage, Region};
use shard::{
    CharacterRecord, CommandCaller, CommandId, Inbound, Outbound, PacketBatch, PacketQueues, Shard, ShardStats,
};
use std::collections::HashMap;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::Instant;
use tokio::sync::oneshot;
use world::{GameTime, Role, SessionId};

/// The widest line of a command's answer in the chat, in characters.
const CHAT_WIDTH: usize = 120;

/// The most chat lines of a command's answer.
const CHAT_LINES: usize = 20;

/// The most inbox messages one step handles before timers, ticks and the flush: a flood of messages cannot starve
/// the timers or hold the output back.
pub(crate) const MESSAGE_BUDGET: usize = 1024;

/// Work for a shard thread from a host command (`crate::commands`): it runs between two messages, with the host.
pub(crate) type HostTask = Box<dyn FnOnce(&mut ShardHost) + Send>;

/// A message to a shard thread: the shard's own inbox messages, and what only the host knows about.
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
    /// A host command's work on this shard (admitted like a command).
    Task(HostTask),
    /// The answer to a `$` line of a session, for its chat.
    GameAnswer { session: SessionId, answer: GameAnswer },
    /// The manual clock moved to this time: run what became due by then. Wakes are handled in inbox order, each at
    /// its own time, so a message queued between two advances sees the first and not the second.
    Wake(GameTime),
    /// The runtime stops: end the thread.
    Halt,
}

impl std::fmt::Debug for Envelope {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Enter(entering) => f.debug_tuple("Enter").field(entering).finish(),
            Self::Message(message) => f.debug_tuple("Message").field(message).finish(),
            Self::Exit { session, .. } => f.debug_struct("Exit").field("session", session).finish_non_exhaustive(),
            Self::Saved(answer) => f.debug_tuple("Saved").field(answer).finish(),
            Self::Command { name, caller, .. } => f
                .debug_struct("Command")
                .field("name", name)
                .field("caller", caller)
                .finish_non_exhaustive(),
            Self::Inspect(_) => f.write_str("Inspect"),
            Self::Task(_) => f.write_str("Task"),
            Self::GameAnswer { session, answer } => f
                .debug_struct("GameAnswer")
                .field("session", session)
                .field("answer", answer)
                .finish(),
            Self::Wake(at) => f.debug_tuple("Wake").field(at).finish(),
            Self::Halt => f.write_str("Halt"),
        }
    }
}

/// A character entering, with the host's end of its session.
#[derive(Debug)]
pub(crate) struct Entering {
    pub(crate) session: SessionId,
    pub(crate) account: AccountId,
    pub(crate) role: Role,
    pub(crate) record: CharacterRecord,
    /// The highest version the save worker took for the character: the shard numbers its saves above it.
    pub(crate) save_floor: u64,
    pub(crate) channel: ChannelId,
    pub(crate) slot: CharacterSlot,
    pub(crate) region: Region,
    /// The character's stored progress: what a save writes besides what the world changed.
    pub(crate) entered: CharacterStats,
    pub(crate) outbox: Outbox,
    pub(crate) inbound: InboundReceiver,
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
pub(crate) enum Phase {
    /// The character is (or is being put) in the world.
    InWorld,
    /// The shard let go of the character; its final save, if any, is not answered yet.
    Left { final_save: Option<u64> },
}

/// The host's record of a session on its shard.
#[derive(Debug)]
pub(crate) struct Held {
    pub(crate) character: CharacterId,
    /// The character's account and slot (where the save worker reads it again).
    pub(crate) account: AccountId,
    slot: CharacterSlot,
    entered: CharacterStats,
    pub(crate) outbox: Outbox,
    pub(crate) phase: Phase,
    /// What its account may do (for its `$` lines).
    pub(crate) role: Role,
    /// The channel it plays on.
    pub(crate) channel: ChannelId,
    /// Its client's codepage.
    pub(crate) codepage: Codepage,
    /// The lobby's completion of the exit, once the connection ended.
    done: Option<ExitCompletion>,
    /// The final save failed for good: the exit completes as unsaved, so a granted channel move is cancelled (D22).
    unsaved: bool,
}

/// The sessions' inbound queues (the lobby's), as the shard reads them; the captures, and the `$` lines taken out of
/// the queues for the command front end.
#[derive(Debug, Default)]
pub(crate) struct HostQueues {
    receivers: HashMap<SessionId, InboundReceiver>,
    /// The sessions whose packets are captured (`packets.capture`).
    pub(crate) captures: HashMap<SessionId, Capture>,
    /// `$` lines read from the queues, for the command front end (never for the shard's handlers).
    commands: Vec<(SessionId, Box<str>)>,
    /// Lines injected as if the session had sent them (`packets.inject`), read after its queue's.
    pub(crate) injected: Vec<(SessionId, Box<str>)>,
    /// Sessions disconnected in this step: nothing more is read from their inbound queues, which close with their
    /// output queues after the step's flush (`docs/spec/world/saves.md` §3). Closing the inbound queue earlier would
    /// let the lobby see the world's end (`WorldLink::is_closed`) and close the connection before the step's last
    /// notice is in its output queue.
    closing: Vec<SessionId>,
    /// Answers to `$` lines, written after the step's flush: a command's effect (a `tp`) is in the step's output,
    /// and its answer must not overtake it.
    answers: Vec<(SessionId, String)>,
    /// The batch the queues swap with: warm, so a busy session allocates nothing per packet (D30).
    scratch: InboundBatch,
}

/// Whether a line a client sent is a `$` command line, which goes to the command front end (`control::game`) instead
/// of a packet handler (`docs/spec/toolkit/commands.md` §6; reference server: channel session).
#[must_use]
pub fn is_command_line(line: &str) -> bool {
    line.starts_with(packets::chat::COMMAND_PREFIX) && CommandLine::is_command(game_api::header_of(line))
}

/// The packets that answer a `$` line in its player's chat: `say` lines from the player's own character, green when
/// it ran, red when it failed (reference server: command handler, its result colours), cut into lines of 120
/// characters, at most 20 (`commands.md` §6); none when the player may not run the command.
#[must_use]
pub fn answer_packets(character: CharacterId, answer: &GameAnswer) -> Vec<String> {
    match answer {
        GameAnswer::Silent => Vec::new(),
        GameAnswer::Done(text) => game_answer_packets(character, text, ChatColor::GREEN),
        GameAnswer::Failed(text) => game_answer_packets(character, text, ChatColor::RED),
    }
}

fn game_answer_packets(character: CharacterId, text: &str, color: ChatColor) -> Vec<String> {
    control::game::chat_lines(text, CHAT_WIDTH, CHAT_LINES)
        .into_iter()
        .map(|line| {
            let speech = Speech {
                speaker: EntityRef::player(character),
                color,
                message: ChatText::new(&line),
            };
            let mut packet = String::new();
            proto::encode_into(&speech, &mut packet);
            packet
        })
        .collect()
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
        let Self {
            scratch,
            captures,
            commands,
            injected,
            ..
        } = self;
        let mut capture = captures.get_mut(&session);
        let mut route = |line: &str| {
            if let Some(capture) = capture.as_deref_mut() {
                capture.record(Direction::In, line);
            }
            // A `$` line goes to the command front end instead of a packet handler (reference server: channel
            // session).
            if is_command_line(line) {
                commands.push((session, line.into()));
            } else {
                batch.push(line);
            }
        };
        for line in scratch.lines() {
            route(line);
        }
        if !injected.is_empty() {
            for (_, line) in injected.extract_if(.., |(owner, _)| *owner == session) {
                route(&line);
            }
        }
    }
}

impl HostQueues {
    fn close(&mut self, session: SessionId) {
        if let Some(receiver) = self.receivers.remove(&session) {
            receiver.close();
        }
        self.captures.remove(&session);
        self.injected.retain(|(owner, _)| *owner != session);
    }
}

/// How long a shard thread that ends waits for a recording's write that runs.
const LAST_WRITE_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// One shard thread.
pub(crate) struct ShardHost {
    pub(crate) index: usize,
    pub(crate) shard: Shard,
    inbox: Receiver<Envelope>,
    clock: Arc<Clock>,
    hub: Arc<Hub>,
    pub(crate) sessions: HashMap<SessionId, Held>,
    /// The session of each character the shard holds (or is putting in the world).
    in_world: HashMap<CharacterId, SessionId>,
    pub(crate) queues: HostQueues,
    replies: HashMap<CommandId, oneshot::Sender<Result<String, CommandError>>>,
    next_command: u64,
    /// What the shard asked of the host, taken out to be carried out (kept warm).
    outbound: Vec<Outbound>,
    /// On the manual clock, the time of the last wake handled: the time of everything that follows it in the inbox.
    manual_now: GameTime,
    /// How long its steps take (`metrics`).
    pub(crate) metrics: StepMetrics,
    /// Where `record.stop` writes its recordings, and a recording still running (or kept) when the thread ends.
    pub(crate) recordings: std::path::PathBuf,
    /// Its stopped recordings on their way to a file, outside the inbox (`record.stop`): reserved while one is
    /// written, holding one whose file could not be written; while it is not free no new recording starts, so a shard
    /// holds at most one stopped recording.
    pub(crate) recording_slot: std::sync::Arc<crate::record::RecordingSlot>,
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
            metrics: StepMetrics::new(),
            recordings: std::path::PathBuf::from(crate::config::DEFAULT_RECORDINGS),
            recording_slot: std::sync::Arc::default(),
            poisoned: false,
            halted: false,
        }
    }

    /// Writes a recording still running at the end of the thread to `recordings`.
    pub(crate) fn with_recordings(mut self, recordings: std::path::PathBuf) -> Self {
        self.recordings = recordings;
        self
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
        telemetry::set_thread_role(telemetry::ThreadRole::Shard);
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
            // The step starts once there is something to do: the wait is not part of it.
            let started = Instant::now();
            let step = self.clock.now();
            let mut handled = 0;
            if let Some(envelope) = first {
                self.envelope(envelope, self.time(step));
                handled += 1;
            }
            for _ in 1..MESSAGE_BUDGET {
                if self.halted {
                    break;
                }
                match self.inbox.try_recv() {
                    Ok(envelope) => {
                        self.envelope(envelope, self.time(step));
                        handled += 1;
                    }
                    Err(_) => break,
                }
            }
            if !self.poisoned && !self.halted {
                self.end_step(self.time(step));
            }
            self.metrics.step(started.elapsed(), handled, self.shard.stats());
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
        self.flush_step();
    }

    /// The step's output to the connections' queues, the answers of `$` lines, then what the step asked, then the
    /// connections the step ended close. The end of every step; a recording's start runs it first, so the recording
    /// starts with nothing pending.
    pub(crate) fn flush_step(&mut self) {
        if self.poisoned {
            return;
        }
        let sessions = &self.sessions;
        let captures = &mut self.queues.captures;
        let flushed = catch_unwind(AssertUnwindSafe(|| {
            self.shard.flush_output(&mut |flushed| {
                if let Some(held) = sessions.get(&flushed.session) {
                    // A closed queue is a connection that is ending: its exit follows.
                    let _ = held.outbox.push(flushed.bytes);
                }
                if let Some(capture) = captures.get_mut(&flushed.session) {
                    capture.record_output(flushed.bytes);
                }
            });
        }));
        if flushed.is_err() {
            self.poison("flush");
            return;
        }
        let mut answers = std::mem::take(&mut self.queues.answers);
        for (session, packet) in answers.drain(..) {
            self.send_text(session, &packet);
        }
        self.queues.answers = answers;
        self.carry_out();
        // The step's output is in the queues: the connections the step ended may close now, both ways.
        let mut closing = std::mem::take(&mut self.queues.closing);
        for session in closing.drain(..) {
            if let Some(held) = self.sessions.get(&session) {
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

    /// Hands a message to the shard, then carries out what it asked, and hands the `$` lines it read to the command
    /// front end.
    pub(crate) fn handle(&mut self, message: Inbound, now: GameTime) {
        if self.guarded("a message", |shard, queues| shard.handle(message, now, queues)) {
            self.carry_out();
        }
        self.hand_over_commands();
    }

    /// The time of what the thread handles now, for a host task (between two messages).
    pub(crate) fn task_time(&self) -> GameTime {
        self.time(self.clock.now())
    }

    /// Hands the `$` lines read from the queues to the command front end (`control::game`), each with the way to
    /// answer its player; when the front end is not there or is full, the player is told at once.
    fn hand_over_commands(&mut self) {
        if self.queues.commands.is_empty() {
            return;
        }
        let mut commands = std::mem::take(&mut self.queues.commands);
        for (session, line) in commands.drain(..) {
            let Some(held) = self.sessions.get(&session).filter(|held| held.phase == Phase::InWorld) else {
                continue;
            };
            let world = self.shard.world();
            let Some(name) = world
                .player_by_session(session)
                .and_then(|key| world.player(key))
                .map(|p| p.name.clone())
            else {
                continue;
            };
            let caller = control::PlayerCaller {
                session,
                channel: held.channel,
                role: held.role,
                name,
            };
            let (hub, shard) = (Arc::clone(&self.hub), self.index);
            let reply: control::game::GameReply = Box::new(move |answer| {
                let _ = hub.send(shard, Envelope::GameAnswer { session, answer });
            });
            let command = control::game::GameCommand { caller, line, reply };
            if let Err(refused) = self.hub.hand_over_command(command) {
                self.answer_game_line(session, &refused);
            }
        }
        self.queues.commands = commands;
    }

    /// Writes the answer to a `$` line in its player's chat after the step's flush ([`answer_packets`]).
    pub(crate) fn answer_game_line(&mut self, session: SessionId, answer: &GameAnswer) {
        let Some(character) = self.sessions.get(&session).map(|held| held.character) else {
            return;
        };
        for packet in answer_packets(character, answer) {
            self.queues.answers.push((session, packet));
        }
    }

    /// Sends a packet, as text, straight to a session's connection (outside the shard's step: an answer of a command,
    /// an injected line), and captures it.
    pub(crate) fn send_text(&mut self, session: SessionId, text: &str) -> bool {
        let Some(held) = self.sessions.get(&session) else {
            return false;
        };
        let mut encoded = Vec::with_capacity(text.len());
        held.codepage.encode_into(text, &mut encoded);
        let sent = held.outbox.push_channel_packet(&encoded).is_ok();
        if let Some(capture) = self.queues.captures.get_mut(&session) {
            capture.record(Direction::Out, text);
        }
        sent
    }

    fn envelope(&mut self, envelope: Envelope, now: GameTime) {
        if matches!(
            envelope,
            Envelope::Enter(_)
                | Envelope::Command { .. }
                | Envelope::Inspect(_)
                | Envelope::Task(_)
                | Envelope::Wake(_)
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
            Envelope::Task(task) => task(self),
            Envelope::GameAnswer { session, answer } => self.answer_game_line(session, &answer),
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
            record,
            save_floor,
            channel,
            slot,
            region,
            entered,
            outbox,
            inbound,
        } = entering;
        let character = record.id;
        if self.shard.is_stopped() {
            // The stop overtook the entry (the gate saw the shard running): nothing will ever save or remove the
            // character here, so the session is let go at once. Its connection ends and its exit completes at once.
            tracing::warn!(shard = self.index, %session, %character, "the shard stopped: the character is refused");
            outbox.close();
            inbound.close();
            self.hub.release(character, session);
            return;
        }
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
                role,
                channel,
                codepage: region.codepage(),
                done: None,
                unsaved: false,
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
            Outbound::ChannelMove { session, channel, .. } => {
                // The move itself (ticket, `mz`, `it`, the end of the connection) is task 2.8's.
                tracing::warn!(shard = self.index, %session, %channel, "channel moves are not carried out yet");
            }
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
        self.queues.captures.clear();
        self.queues.injected.clear();
        self.queues.commands.clear();
        self.in_world.clear();
        self.replies.clear();
    }

    fn envelope_when_poisoned(&mut self, envelope: Envelope) {
        match envelope {
            Envelope::Enter(entering) => {
                entering.outbox.abort();
                entering.inbound.close();
                self.hub.release(entering.record.id, entering.session);
            }
            // The shard's state was lost with the panic: nothing was saved since the last save.
            Envelope::Exit { done, .. } => done.complete_unsaved(),
            Envelope::Halt => self.halted = true,
            Envelope::Message(_)
            | Envelope::Saved(_)
            | Envelope::Command { .. }
            | Envelope::Inspect(_)
            | Envelope::Task(_)
            | Envelope::GameAnswer { .. }
            | Envelope::Wake(_) => {}
        }
    }

    /// The thread ends: exits still waiting for a final save complete now (the stop's deadline passed), so the lobby
    /// does not report them as dropped.
    fn finish(&mut self) {
        // A write still running (a `record.stop` just before the end) gets its time; a recording it could not write,
        // and one still running, get a last try here.
        let kept = self.recording_slot.last(LAST_WRITE_WAIT);
        for recording in [kept, self.shard.stop_recording().map(Box::new)].into_iter().flatten() {
            match crate::record::write(&self.recordings, &recording) {
                Ok(path) => {
                    tracing::info!(shard = self.index, path = %path.display(), "a recording was written as the shard ended");
                }
                Err(error) => {
                    tracing::error!(shard = self.index, %error, "a recording was lost: its file could not be written")
                }
            }
        }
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
