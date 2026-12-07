//! A shard thread: runs one [`Shard`] on the real (or manual) clock, feeds it its inbox, and carries out what it asks
//! (`docs/spec/world/saves.md` §2, the shard loop of `docs/plan/phase-2.md`).
//!
//! ```text
//! loop:
//!   wait for a message, at most until the shard's next deadline (no polling floor)
//!   handle it and up to MESSAGE_BUDGET more that are already waiting, each followed by what it asked of the host
//!   run due timers, tick active maps
//!   flush the output to the connections' queues, then answer the step's commands and carry out the rest of what the
//!   step asked
//! ```
//!
//! The shard keeps its own [`Reading`] of the clock and its own time, which never goes back: a clock change (freeze,
//! resume, advance) reaches it as an inbox message and takes effect when the shard takes it, so the messages queued
//! ahead of it run at the time before, and those queued after it at the time after (`docs/spec/toolkit/commands.md`
//! §9).

use crate::capture::{Capture, Direction};
use crate::clock::{Clock, Reading};
use crate::convert;
use crate::hub::{Hub, ShardState, Take};
use crate::joins::{JOIN_END, JoinWatch};
use crate::metrics::StepMetrics;
use crate::saves::{SaveAnswer, SaveJob, SaveOutcome};
use content::CellPos;
use control::GameAnswer;
use game_api::CommandError;
use ids::{AccountId, ChannelId, CharacterId, CharacterSlot, MapId};
use lobby::{ExitCompletion, InboundBatch, InboundReceiver, SessionHandle};
use net::Outbox;
use packets::channel::{ChannelMove, ChannelTravel, Travel};
use packets::chat::{ChatColor, ChatText, CommandLine, Speech};
use packets::entity::EntityRef;
use persistence::{Character, CharacterStats};
use proto::{Codepage, Region};
use shard::{
    CommandCaller, CommandId, Commit, Inbound, Outbound, PacketBatch, PacketQueues, ReconcileReport, Shard, ShardStats,
};
use std::collections::{HashMap, VecDeque};
use std::net::SocketAddrV4;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};
use tokio::sync::oneshot;
use world::{GameTime, Role, SessionId};

/// The widest line of a command's answer in the chat, in characters.
const CHAT_WIDTH: usize = 120;

/// The most chat lines of a command's answer.
const CHAT_LINES: usize = 20;

/// The most `$` lines of one session handed to the command front end and not answered yet: beyond, the session's
/// further lines are answered "too many commands", so one session's burst cannot take the shared queue's places
/// (`control::game::GAME_QUEUE`) from the others.
pub(crate) const SESSION_LINES: usize = 2;

/// The most inbox messages one step handles before timers, ticks and the flush: a flood of messages cannot starve
/// the timers or hold the output back.
pub(crate) const MESSAGE_BUDGET: usize = 1024;

/// The most batches of due work (each at most the shard's timer budget, then the ticks and the flush) a clock change
/// runs before the next inbox message: work that is still due after them keeps scheduling itself at no delay (a bug of
/// a system), and the shard goes back to its inbox rather than hang the world.
const DRAIN_BATCHES: usize = 256;

/// What separates the words of a client's line (`proto::Reader::channel_line`): what comes before its header.
const SEPARATORS: [char; 2] = [' ', '^'];

/// Work for a shard thread from a host command (`crate::commands`): it runs between two messages, with the host.
pub(crate) type HostTask = Box<dyn FnOnce(&mut ShardHost) + Send>;

/// An answer of a host task sent after the flush of the step it ran in ([`ShardHost::after_flush`]).
pub(crate) type FlushedAnswer = Box<dyn FnOnce() + Send>;

/// Completed once an injected `$` line was handled: after the flush of the step that wrote its answer in the chat
/// (or its refusal), so the command's effect and its answer are in the connection's queue (council L4). `true` when
/// the player got a chat answer, `false` when there was none (a silent role refusal, an output queue that refused
/// it). Dropped uncompleted when the line was never answered (the player left, the shard failed).
pub(crate) type LineDone = oneshot::Sender<bool>;

/// The item and gold events of an older session's state a takeover hands to the new session (not known to be stored).
type HandedOver = (Vec<world::items::PendingEvent>, Vec<world::PendingGoldEvent>);

/// A `$` line read from a session's queue (or injected), for the command front end.
#[derive(Debug)]
struct GameLine {
    session: SessionId,
    line: Box<str>,
    done: Option<LineDone>,
}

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
    /// A command, answered on `reply`. `line` is the number of the caller's `$` line it runs for
    /// ([`control::PlayerCaller::line`]), on the player's own shard: a channel move it asks for waits for that line's
    /// chat answer.
    Command {
        name: Box<str>,
        args: Box<str>,
        caller: CommandCaller,
        line: Option<u64>,
        reply: oneshot::Sender<Result<String, CommandError>>,
    },
    /// A view of the shard, answered on the sender.
    Inspect(oneshot::Sender<ShardView>),
    /// A host command's work on this shard (admitted like a command).
    Task(HostTask),
    /// The answer to a `$` line of a session, for its chat; the line's place among the session's waiting lines is
    /// free again. `line` is the line's number ([`control::PlayerCaller::line`]); `done` is an injected line's
    /// completion, completed after the flush that writes the answer.
    GameAnswer {
        session: SessionId,
        line: u64,
        answer: GameAnswer,
        done: Option<LineDone>,
    },
    /// The clock changed (frozen, resumed or advanced): the shard reads time as `reading` from now on and runs what
    /// became due. Changes are handled in inbox order, each at its own time, so a message queued between two advances
    /// sees the first and not the second. `done` is answered once the shard ran everything due by then and flushed
    /// its output; dropped when the shard is poisoned or ends first.
    ClockChange {
        reading: Reading,
        done: Option<oneshot::Sender<ChangeRun>>,
    },
    /// A new content version (`docs/spec/content/reload.md` §4, D39): the shard switches to it when it takes the
    /// message, in inbox order with clock changes and other commits, and queues its reconcile work. `done` is answered
    /// once that work ran and the output was flushed; dropped when the shard is poisoned or ends first.
    Content {
        commit: Commit,
        done: Option<oneshot::Sender<CommitRun>>,
    },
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
            Self::GameAnswer { session, answer, .. } => f
                .debug_struct("GameAnswer")
                .field("session", session)
                .field("answer", answer)
                .finish_non_exhaustive(),
            Self::ClockChange { reading, .. } => f
                .debug_struct("ClockChange")
                .field("reading", reading)
                .finish_non_exhaustive(),
            Self::Content { commit, .. } => f
                .debug_struct("Content")
                .field("commit", commit)
                .finish_non_exhaustive(),
            Self::Halt => f.write_str("Halt"),
        }
    }
}

/// How a shard ran a clock change: the answer of [`Envelope::ClockChange`]'s completion.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChangeRun {
    /// It ran everything due by the change's time and flushed its output.
    Settled,
    /// Work was still due after [`DRAIN_BATCHES`] batches (a timer that keeps scheduling itself at no delay): the
    /// shard went back to its inbox with it, and the change is answered at once rather than never (council L5).
    Unsettled,
}

/// How a shard ran a commit: the answer of [`Envelope::Content`]'s completion.
#[derive(Clone, Debug)]
pub(crate) struct CommitRun {
    /// How long the shard took to take the commit (the switch and the queueing of its reconcile work).
    pub(crate) step: Duration,
    /// What the commit's reconcile did; `None` when the shard reconciled nothing yet (it is stopped).
    pub(crate) report: Option<ReconcileReport>,
    /// The map and channel of each item that ran (`content_answers::places`).
    pub(crate) places: Vec<Option<(MapId, ChannelId)>>,
    /// When the shard answered: an answer after the settling's deadline is `unsettled`, however soon it is read
    /// (council P3B r2, W3).
    pub(crate) at: Instant,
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
    /// Its time when it handled the inspection.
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

/// A channel move the shard asked for, on its way (`docs/spec/world/channels.md` §2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Moving {
    /// None.
    No,
    /// The move waits for the answer to this save; a save not written cancels it. `line` is the player's own `$`
    /// line that asked for it, until that line is answered.
    AfterSave {
        channel: ChannelId,
        version: u64,
        line: Option<u64>,
    },
    /// The lobby granted it: `mz` and `it` go out after this step's flush (or, while the player's own `$` line that
    /// asked for it is not answered, after the flush that writes its answer), then the connection closes.
    Granted { address: SocketAddrV4, line: Option<u64> },
}

/// The host's record of a session on its shard.
#[derive(Debug)]
pub(crate) struct Held {
    pub(crate) character: CharacterId,
    /// The character's name: listed while the session leaves, when the player is out of the world's table.
    pub(crate) name: Box<str>,
    /// The highest save version sent for the session, and the highest the database confirmed: listed while the
    /// session leaves (`sessions.list`), until its final save is answered.
    pub(crate) saves: HeldSaves,
    /// The character's account and slot (where the save worker reads it again).
    pub(crate) account: AccountId,
    slot: CharacterSlot,
    entered: CharacterStats,
    pub(crate) outbox: Outbox,
    pub(crate) phase: Phase,
    /// What its account may do (for its `$` lines).
    pub(crate) role: Role,
    /// Its `$` lines handed to the command front end and not answered yet (at most [`SESSION_LINES`]).
    lines: usize,
    /// A line beyond [`SESSION_LINES`] was refused in this step: the further ones of the step are dropped without
    /// another refusal, so one inbound burst stages one refusal, not one per line (council L6).
    refused: bool,
    /// The channel it plays on.
    pub(crate) channel: ChannelId,
    /// Its client's codepage.
    pub(crate) codepage: Codepage,
    /// The lobby's completion of the exit, once the connection ended.
    done: Option<ExitCompletion>,
    /// The final save failed for good: the exit completes as unsaved, so a granted channel move is cancelled (D22).
    unsaved: bool,
    /// The lobby's session, for a channel move.
    handle: SessionHandle,
    moving: Moving,
    /// The ends of its map joins are marked (`packets.mark_joins`): its output is read for them.
    pub(crate) joins: Option<Box<JoinWatch>>,
}

/// What the host knows of a session's saves without its player (see [`Held::saves`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct HeldSaves {
    /// The highest version sent to the save worker (the stored version at entry).
    pub(crate) sent: u64,
    /// The highest version the database confirmed (the stored version at entry).
    pub(crate) confirmed: u64,
}

/// The sessions' inbound queues (the lobby's), as the shard reads them; the captures, and the `$` lines taken out of
/// the queues for the command front end.
#[derive(Debug, Default)]
pub(crate) struct HostQueues {
    receivers: HashMap<SessionId, InboundReceiver>,
    /// The sessions whose packets are captured (`packets.capture`).
    pub(crate) captures: HashMap<SessionId, Capture>,
    /// `$` lines read from the queues, for the command front end (never for the shard's handlers).
    commands: Vec<GameLine>,
    /// Lines injected as if the session had sent them (`packets.inject`), read after its queue's; a `$` line with the
    /// completion of its answer.
    pub(crate) injected: Vec<(SessionId, Box<str>, Option<LineDone>)>,
    /// Sessions refused a `$` line in this step ([`Held::refused`]), cleared after the flush.
    refused: Vec<SessionId>,
    /// Sessions disconnected in this step: nothing more is read from their inbound queues, which close with their
    /// output queues after the step's flush (`docs/spec/world/saves.md` §3). Closing the inbound queue earlier would
    /// let the lobby see the world's end (`WorldLink::is_closed`) and close the connection before the step's last
    /// notice is in its output queue.
    closing: Vec<SessionId>,
    /// Answers to `$` lines, written after the step's flush: a command's effect (a `tp`) is in the step's output,
    /// and its answer must not overtake it. Each answer's packets in order; the first starts the answer, the last
    /// carries the injected line's completion, if any, told whether every packet reached the connection's queue.
    answers: Vec<StagedAnswer>,
    /// The batch the queues swap with: warm, so a busy session allocates nothing per packet (D30).
    scratch: InboundBatch,
}

/// The `$` command line a client sent, from its first word on, or `None` when the line is not one: a command line
/// goes to the command front end (`control::game`) instead of a packet handler (`docs/spec/toolkit/commands.md` §6;
/// reference server: channel session). It is read by the header the handlers and the wire log read (separators before
/// it skipped), the one rule of the host and the simulator.
#[must_use]
pub fn command_line(line: &str) -> Option<&str> {
    command_of(line, game_api::header_of(line))
}

/// [`command_line`] of a line whose header (`game_api::header_of`) is `header`.
fn command_of<'a>(line: &'a str, header: &str) -> Option<&'a str> {
    CommandLine::is_command(header).then(|| line.trim_start_matches(SEPARATORS))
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
                speaker: EntityRef::player(character).into(),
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
        let mut route = |line: &str, done: Option<LineDone>| {
            // One reading of the line, by the header the handlers and the wire log read (separators before it
            // skipped), decides where it goes and what is kept of it: a line the wire log hides
            // (`packets::carries_secret`) is never captured whole (council J4).
            let header = game_api::header_of(line);
            if let Some(capture) = capture.as_deref_mut() {
                // A command's arguments may hold a secret (a fixture's password): only its name is kept.
                capture.record(
                    Direction::In,
                    if packets::carries_secret(header) { header } else { line },
                );
            }
            // A `$` line goes to the command front end instead of a packet handler (reference server: channel
            // session), from its first word on.
            if let Some(command) = command_of(line, header) {
                commands.push(GameLine {
                    session,
                    line: command.into(),
                    done,
                });
            } else {
                // Only a `$` line carries a completion (`packets.inject` reads the header the same way).
                batch.push(line);
            }
        };
        for line in scratch.lines() {
            route(line, None);
        }
        if !injected.is_empty() {
            for (_, line, done) in injected.extract_if(.., |(owner, _, _)| *owner == session) {
                route(&line, done);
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
        self.injected.retain(|(owner, _, _)| *owner != session);
    }
}

/// How long a shard thread that ends waits for a recording's write that runs.
pub(crate) const LAST_WRITE_WAIT: std::time::Duration = std::time::Duration::from_secs(30);

/// What a session's `$` line answer goes back to its shard thread with: the answer the front end gave, or none when it
/// dropped the line unanswered. Dropped, it sends [`Envelope::GameAnswer`], which gives the session's place back
/// ([`SESSION_LINES`]) and writes the answer.
struct PendingLine {
    hub: Arc<Hub>,
    shard: usize,
    session: SessionId,
    line: u64,
    answer: Option<GameAnswer>,
    done: Option<LineDone>,
}

impl PendingLine {
    /// The front end's answer, sent back as the guard drops.
    fn reply(mut self, answer: GameAnswer) {
        self.answer = Some(answer);
    }
}

impl Drop for PendingLine {
    fn drop(&mut self) {
        let answer = self.answer.take().unwrap_or(GameAnswer::Silent);
        let _ = self.hub.send(
            self.shard,
            Envelope::GameAnswer {
                session: self.session,
                line: self.line,
                answer,
                done: self.done.take(),
            },
        );
    }
}

/// The answer to a session's `$` line beyond [`SESSION_LINES`].
const TOO_MANY_LINES: &str = "too many commands at once; wait for their answers";

/// One packet of a `$` line's chat answer, staged until the step's flush ([`HostQueues::answers`]).
#[derive(Debug)]
struct StagedAnswer {
    session: SessionId,
    packet: String,
    /// The answer's first packet.
    first: bool,
    /// On the answer's last packet: an injected line's completion.
    done: Option<LineDone>,
}

/// Where a command's answer goes.
type CommandReply = oneshot::Sender<Result<String, CommandError>>;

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
    replies: HashMap<CommandId, CommandReply>,
    /// Commands answered, sent after the step's flush: the answer must not overtake the command's effect on this
    /// shard's connections (a `tp` on another shard than the caller's, a channel move's `mz`). Never held longer: a
    /// shard's answer may be what another shard's move waits for (council B S1).
    answered: Vec<(CommandReply, Result<String, CommandError>)>,
    /// The session and number of the `$` line whose command the shard runs now, if it runs one for a player on its
    /// own shard: a channel move it asks for that player waits for that line's answer.
    running_line: Option<(SessionId, u64)>,
    /// The number of the next `$` line handed to the command front end.
    next_line: u64,
    /// Injected lines' completions, sent with the step's command answers (after the moves' packets).
    line_dones: Vec<(LineDone, bool)>,
    /// Host tasks' answers sent after the step's flush, likewise (an injected line's effect).
    flushed_answers: Vec<FlushedAnswer>,
    next_command: u64,
    /// What the shard asked of the host, taken out to be carried out (kept warm).
    outbound: Vec<Outbound>,
    /// How long its steps take (`metrics`).
    pub(crate) metrics: StepMetrics,
    /// Where `record.stop` writes its recordings, and a recording still running (or kept) when the thread ends.
    pub(crate) recordings: std::path::PathBuf,
    /// Its stopped recordings on their way to a file, outside the inbox (`record.stop`): reserved while one is
    /// written, holding one whose file could not be written; while it is not free no new recording starts, so a shard
    /// holds at most one stopped recording.
    pub(crate) recording_slot: std::sync::Arc<crate::record::RecordingSlot>,
    /// How its recordings are written ([`crate::record::write`], or a test's stand-in).
    pub(crate) writer: crate::record::Writer,
    /// How this shard reads the clock: switched only by the clock changes it takes from its inbox.
    reading: Reading,
    /// The time of what the thread handles now; it never goes back.
    now: GameTime,
    /// Clock changes taken whose completion waits until nothing is due any more (a step's budget left work). At most
    /// the one being drained: a drain that reaches [`DRAIN_BATCHES`] answers every change it holds.
    settling: Vec<oneshot::Sender<ChangeRun>>,
    /// Commits taken whose completion waits until their reconcile work ran and its output was flushed, with how long
    /// the shard took to take each. At most the last one: a newer commit answers the older at once.
    committing: Vec<(oneshot::Sender<CommitRun>, Duration)>,
    /// Envelopes taken from the inbox that wait, in order, behind a clock change that waits for a commit's reconcile
    /// work to run at the time before it ([`ShardHost::reconcile_before_clock_change`]). Empty nearly always. Each
    /// keeps its place in the inbox's bound until it runs.
    held: VecDeque<Envelope>,
    /// Whether this step already ran a clock change's drain of reconcile work: one per step.
    drained: bool,
    /// The most batches of such a drain ([`DRAIN_BATCHES`]; fewer in tests).
    pub(crate) drain_batches: usize,
    /// Where its blocks of item numbers come from (`None` in tests without a database).
    item_ids: Option<crate::item_ids::ItemIdBlocks>,
    /// When a day begins, and the day the shard was last told (`Inbound::DayChanged`); `None` until the first step.
    day_config: crate::config::DayConfig,
    day: Option<u32>,
    /// A panic escaped the shard core: the shard's state cannot be trusted any more.
    poisoned: bool,
    halted: bool,
}

impl ShardHost {
    pub(crate) fn new(index: usize, shard: Shard, inbox: Receiver<Envelope>, clock: Arc<Clock>, hub: Arc<Hub>) -> Self {
        // Shared with the shard's link: the runtime's stop reads it from outside the thread.
        let recording_slot = hub
            .shards
            .get(index)
            .map(|link| Arc::clone(&link.recording))
            .unwrap_or_default();
        Self {
            index,
            shard,
            inbox,
            hub,
            sessions: HashMap::new(),
            in_world: HashMap::new(),
            queues: HostQueues::default(),
            replies: HashMap::new(),
            answered: Vec::new(),
            running_line: None,
            next_line: 1,
            line_dones: Vec::new(),
            flushed_answers: Vec::new(),
            next_command: 1,
            outbound: Vec::new(),
            metrics: StepMetrics::new(),
            recordings: std::path::PathBuf::from(crate::config::DEFAULT_RECORDINGS),
            recording_slot,
            writer: crate::record::write,
            reading: clock.reading(),
            now: GameTime::ZERO,
            settling: Vec::new(),
            committing: Vec::new(),
            held: VecDeque::new(),
            drained: false,
            drain_batches: DRAIN_BATCHES,
            clock,
            item_ids: None,
            day_config: crate::config::DayConfig::default(),
            day: None,
            poisoned: false,
            halted: false,
        }
    }

    /// Tells the shard when a day begins.
    pub(crate) const fn with_day(mut self, day: crate::config::DayConfig) -> Self {
        self.day_config = day;
        self
    }

    /// Tells the shard the day at its first step and whenever the shard's wall-clock time enters a new one: before the
    /// step's messages, so an entry in the step that crosses the day sees it. Read from the shard's own time (its
    /// wall-clock equivalent), so a manual clock moves days too.
    fn check_day(&mut self) {
        if self.poisoned {
            return;
        }
        let day = self.day_config.day_of(self.clock.wall_time(self.now).unix_micros());
        if self.day != Some(day) {
            self.day = Some(day);
            self.handle(Inbound::DayChanged { day }, self.now);
        }
    }

    /// Reserves its blocks of item numbers with `blocks`.
    pub(crate) fn with_item_ids(mut self, blocks: crate::item_ids::ItemIdBlocks) -> Self {
        self.item_ids = Some(blocks);
        self
    }

    /// Writes a recording still running at the end of the thread to `recordings`.
    pub(crate) fn with_recordings(mut self, recordings: std::path::PathBuf) -> Self {
        self.recordings = recordings;
        self
    }

    /// Writes its recordings with `writer`.
    pub(crate) fn with_writer(mut self, writer: crate::record::Writer) -> Self {
        self.writer = writer;
        self
    }

    /// Reads the clock as this shard keeps it: the time moves on a running clock and stands on a frozen one; it never
    /// goes back.
    fn sample(&mut self) {
        self.now = self.now.max(self.clock.time_of(self.reading));
    }

    /// The thread's loop, until [`Envelope::Halt`] (or every sender is gone).
    pub(crate) fn run(mut self) {
        tracing::debug!(shard = self.index, channels = ?self.shard.config().channels, "shard started");
        telemetry::set_thread_role(telemetry::ThreadRole::Shard);
        while !self.halted {
            self.sample();
            // Envelopes held behind a clock change wait for reconcile work: the thread does not sleep while it holds
            // them (it takes what comes in without waiting, then runs the next batch).
            let deadline = if self.poisoned {
                None
            } else if self.held.is_empty() {
                self.shard.next_deadline()
            } else {
                Some(self.now)
            };
            let first = match Clock::wait_until(self.reading.mode(), self.now, deadline) {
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
            // Read once per step on a running clock; a clock change inside the step moves it for what follows.
            self.sample();
            self.drained = false;
            self.check_day();
            // What waited behind a clock change comes first, in order, inside this step: its output is flushed and its
            // commands answered at the step's end like any other message's.
            let mut handled = self.release_held();
            if let Some(envelope) = first {
                self.envelope(envelope);
                handled += 1;
            }
            while handled < MESSAGE_BUDGET && !self.halted {
                match self.inbox.try_recv() {
                    Ok(envelope) => {
                        self.envelope(envelope);
                        handled += 1;
                    }
                    Err(_) => break,
                }
            }
            if !self.poisoned && !self.halted {
                self.end_step(self.now);
                self.settle();
            }
            self.metrics.step(
                started.elapsed(),
                u64::try_from(handled).unwrap_or(u64::MAX),
                self.shard.stats(),
            );
        }
        self.finish();
    }

    /// Runs everything due at the shard's time, in batches of the step's budgets, each flushed, before the thread takes
    /// another message (`docs/spec/world/saves.md` §2: a clock change runs what became due by its time at once, before
    /// the messages queued after it); then completes the changes taken. Only the stop ([`Hub::stopping`]) or
    /// [`DRAIN_BATCHES`] batches end it early: the rest then runs in the next steps, between messages, and at the
    /// limit the changes taken are answered [`ChangeRun::Unsettled`] at once, so none waits on work that never ends
    /// and their completions do not pile up while it runs.
    fn drain_due(&mut self) {
        for batch in 0.. {
            if self.halted || self.poisoned {
                break;
            }
            self.end_step(self.now);
            if !self.shard.next_deadline().is_some_and(|due| due <= self.now) || self.hub.stopping() {
                break;
            }
            if batch + 1 == DRAIN_BATCHES {
                tracing::error!(
                    shard = self.index,
                    batches = DRAIN_BATCHES,
                    "work is still due after a clock change's batches (a timer keeps scheduling itself at no delay?): \
                     the shard takes its next message before the rest"
                );
                for done in self.settling.drain(..) {
                    let _ = done.send(ChangeRun::Unsettled);
                }
                break;
            }
        }
        self.settle();
    }

    /// Completes the clock changes taken once nothing is due any more at the shard's time: every timer, tick and save
    /// that became due ran and its output was flushed. Work a step's budget left runs in the next steps first (the
    /// loop does not sleep while something is due).
    /// Completes the commits taken too, once their reconcile work ran: the step that ran the last item flushed its
    /// output before this runs.
    fn settle(&mut self) {
        if self.poisoned {
            // Dropped: the changes are reported as not handled.
            self.settling.clear();
            self.committing.clear();
            return;
        }
        if !self.committing.is_empty() && self.shard.reconciles_pending() == 0 {
            self.answer_commits();
        }
        if self.settling.is_empty() {
            return;
        }
        if self.shard.next_deadline().is_some_and(|due| due <= self.now) {
            return;
        }
        for done in self.settling.drain(..) {
            let _ = done.send(ChangeRun::Settled);
        }
    }

    /// Answers the commits taken with what the shard's reconcile did so far.
    fn answer_commits(&mut self) {
        let report = self.shard.reconcile_report().cloned();
        let places = report
            .as_ref()
            .map(|report| crate::content::report::places(report, self.shard.world()))
            .unwrap_or_default();
        let at = Instant::now();
        for (done, step) in self.committing.drain(..) {
            let _ = done.send(CommitRun {
                step,
                report: report.clone(),
                places: places.clone(),
                at,
            });
        }
    }

    /// A commit's reconcile work (within its budget), timers, ticks, the flush, and what they asked. Nothing more runs
    /// once one of them poisoned the shard.
    fn end_step(&mut self, now: GameTime) {
        if !self.guarded("reconcile", |shard, _| shard.run_reconciles(now))
            || !self.guarded("timers", |shard, _| shard.run_due_timers(now))
            || !self.guarded("ticks", |shard, _| shard.tick_active_maps(now))
        {
            return;
        }
        self.flush_step();
    }

    /// The step's output to the connections' queues, the answers of `$` lines, then what the step asked, then the
    /// connections the step ended close (a channel move's `mz` and `it` last, through the captured path), and only
    /// then the step's command answers go (`docs/spec/toolkit/commands.md` §3). The end of every step; a recording's
    /// start runs it first, so the recording starts with nothing pending.
    pub(crate) fn flush_step(&mut self) {
        if self.poisoned {
            return;
        }
        let sessions = &mut self.sessions;
        let captures = &mut self.queues.captures;
        let flushed = catch_unwind(AssertUnwindSafe(|| {
            self.shard.flush_output(&mut |flushed| {
                let Some(held) = sessions.get_mut(&flushed.session) else {
                    return;
                };
                // A closed or overflowing queue is a connection that is ending: its exit follows.
                if held.outbox.push(flushed.bytes).is_err() {
                    return;
                }
                // Only what reached the connection's queue is captured (and answers a `wait.packet`): bytes the
                // client never gets are not its output (council G9, J1).
                if !captures.is_empty()
                    && let Some(capture) = captures.get_mut(&flushed.session)
                {
                    capture.record_output(flushed.bytes);
                }
                // A marked session's map join ends with this step's output to it (never captured: no script sees
                // the line).
                if let Some(watch) = held.joins.as_deref_mut()
                    && watch.joins(flushed.bytes)
                {
                    let _ = held.outbox.push_channel_packet(JOIN_END.as_bytes());
                }
            });
        }));
        if flushed.is_err() {
            self.poison("flush");
            return;
        }
        // The chat answers to `$` lines staged in the step (a refusal) join the step's output first: an answer
        // released below (an injected line's) must not overtake them (council L7).
        let mut answers = std::mem::take(&mut self.queues.answers);
        let mut queued = true;
        for StagedAnswer {
            session,
            packet,
            first,
            done,
        } in answers.drain(..)
        {
            if first {
                queued = true;
            }
            queued &= self.send_text(session, &packet);
            if let Some(done) = done {
                // Answered only when the client gets the whole answer (an output queue that refused it: not).
                self.line_dones.push((done, queued));
            }
        }
        self.queues.answers = answers;
        for session in self.queues.refused.drain(..) {
            if let Some(held) = self.sessions.get_mut(&session) {
                held.refused = false;
            }
        }
        self.carry_out();
        // The step's output is in the queues: the connections the step ended may close now, both ways, a granted
        // channel move's `mz` and `it` last. A move asked for by its player's own `$` line (`$channel.move 2`) waits
        // for that line's answer, and for nothing else: its chat answer reaches the client before `mz`
        // (`docs/spec/world/channels.md` §1 step 6).
        let mut closing = std::mem::take(&mut self.queues.closing);
        closing.retain(|&session| {
            let Some(held) = self.sessions.get_mut(&session) else {
                self.queues.close(session);
                return false;
            };
            if let Moving::Granted { address, line } = held.moving {
                if held.phase == Phase::InWorld && line.is_some() {
                    return true;
                }
                held.moving = Moving::No;
                let slot = held.slot;
                for line in channel_move_packets(address, slot) {
                    // A closed queue is a connection that ended already: its exit follows, and the move the client
                    // never heard of waits until its ticket expires.
                    let _ = self.send_text(session, &line);
                }
            }
            if let Some(held) = self.sessions.get(&session) {
                held.outbox.close();
            }
            self.queues.close(session);
            false
        });
        self.queues.closing = closing;
        // The step's output and its moves are in the connections' queues: its answers may go now.
        for (reply, result) in self.answered.drain(..) {
            let _ = reply.send(result);
        }
        for (done, answered) in self.line_dones.drain(..) {
            let _ = done.send(answered);
        }
        for answer in self.flushed_answers.drain(..) {
            answer();
        }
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

    /// Sends `answer` after the flush of this step (a host task's answer that must not overtake its effect). Dropped,
    /// unsent, when the shard is poisoned first.
    pub(crate) fn after_flush(&mut self, answer: FlushedAnswer) {
        self.flushed_answers.push(answer);
    }

    /// Whether the host holds a session of `account` on this shard, in the world or leaving.
    pub(crate) fn holds_account(&self, account: AccountId) -> bool {
        self.sessions.values().any(|held| held.account == account)
    }

    /// The time of what the thread handles now, for a host task (between two messages).
    pub(crate) const fn task_time(&self) -> GameTime {
        self.now
    }

    /// Hands the `$` lines read from the queues to the command front end (`control::game`), each with the way to
    /// answer its player; when the front end is not there or is full, the player is told at once.
    fn hand_over_commands(&mut self) {
        if self.queues.commands.is_empty() {
            return;
        }
        let mut commands = std::mem::take(&mut self.queues.commands);
        for GameLine { session, line, done } in commands.drain(..) {
            let Some(held) = self
                .sessions
                .get_mut(&session)
                .filter(|held| held.phase == Phase::InWorld)
            else {
                continue;
            };
            if held.lines >= SESSION_LINES {
                // This session's lines only: the others keep their places in the front end's queue (council J2). One
                // refusal per session and step: the rest of a burst is dropped before anything is encoded for it
                // (council L6).
                if !held.refused {
                    held.refused = true;
                    self.queues.refused.push(session);
                    self.answer_game_line(session, &GameAnswer::Failed(TOO_MANY_LINES.into()), done);
                } else {
                    // The step's first refusal is its answer.
                    self.complete_after_flush(done, true);
                }
                continue;
            }
            let world = self.shard.world();
            let Some(name) = world
                .player_by_session(session)
                .and_then(|key| world.player(key))
                .map(|p| p.name.clone())
            else {
                continue;
            };
            // Numbered on the shard: a channel move the line asks for its player waits for this line's answer.
            let number = self.next_line;
            self.next_line += 1;
            let caller = control::PlayerCaller {
                session,
                channel: held.channel,
                role: held.role,
                name,
                line: number,
            };
            // Counted until its answer comes back to this thread ([`Envelope::GameAnswer`]), which the reply sends
            // when it is called, or dropped unanswered (a front end that ended), so a place is never lost.
            if let Some(held) = self.sessions.get_mut(&session) {
                held.lines += 1;
            }
            let pending = PendingLine {
                hub: Arc::clone(&self.hub),
                shard: self.index,
                session,
                line: number,
                answer: None,
                done,
            };
            let reply: control::game::GameReply = Box::new(move |answer| pending.reply(answer));
            let command = control::game::GameCommand { caller, line, reply };
            if let Err((refused, command)) = self.hub.hand_over_command(command) {
                // The refusal is the line's answer, by the same way back.
                (command.reply)(refused);
            }
        }
        self.queues.commands = commands;
    }

    /// Completes an injected line's `done` after this step's flush, which writes its answer first (council L4, L7):
    /// `answered` tells whether the player got a chat answer.
    fn complete_after_flush(&mut self, done: Option<LineDone>, answered: bool) {
        if let Some(done) = done {
            self.after_flush(Box::new(move || {
                let _ = done.send(answered);
            }));
        }
    }

    /// Writes the answer to a `$` line in its player's chat after the step's flush ([`answer_packets`]), and completes
    /// an injected line's `done` then: answered only when a chat answer reached the connection's queue (a role
    /// refusal is silent: not answered).
    pub(crate) fn answer_game_line(&mut self, session: SessionId, answer: &GameAnswer, done: Option<LineDone>) {
        let packets = self
            .sessions
            .get(&session)
            .map(|held| answer_packets(held.character, answer))
            .unwrap_or_default();
        let count = packets.len();
        let mut done = done;
        for (index, packet) in packets.into_iter().enumerate() {
            self.queues.answers.push(StagedAnswer {
                session,
                packet,
                first: index == 0,
                done: if index + 1 == count { done.take() } else { None },
            });
        }
        self.complete_after_flush(done, false);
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
        // Only what reached the connection's queue, as the client reads it (council G9).
        if sent && let Some(capture) = self.queues.captures.get_mut(&session) {
            capture.record_sent(&encoded);
        }
        sent
    }

    fn envelope(&mut self, envelope: Envelope) {
        if !self.held.is_empty() {
            // Behind a clock change that waits: in order, keeping its place in the inbox's bound until it runs.
            self.held.push_back(envelope);
            return;
        }
        if let Some(waits) = self.take(envelope) {
            self.held.push_back(waits);
        }
    }

    /// Whether `envelope` took one of the inbox's places for messages from the outside ([`Hub::send_admitted`],
    /// global changes): it gives it back once it ran.
    const fn admitted(envelope: &Envelope) -> bool {
        matches!(
            envelope,
            Envelope::Enter(_)
                | Envelope::Command { .. }
                | Envelope::Inspect(_)
                | Envelope::Task(_)
                | Envelope::ClockChange { .. }
                | Envelope::Content { .. }
        )
    }

    /// Handles the envelopes held behind a clock change, in order, at the start of a step (so inside it: flushed and
    /// settled at its end), at most the step's message budget; stops at one that has to wait again. How many ran.
    fn release_held(&mut self) -> usize {
        let mut ran = 0;
        while ran < MESSAGE_BUDGET
            && !self.halted
            && let Some(envelope) = self.held.pop_front()
        {
            if let Some(waits) = self.take(envelope) {
                self.held.push_front(waits);
                break;
            }
            ran += 1;
        }
        ran
    }

    /// Runs the reconcile work a commit queued, in batches of the step's budgets at the shard's time, each flushed,
    /// before a clock change moves that time (reload.md §4): a commit followed by `time.advance` reconciles at the
    /// time of the commit, and a timer due at the new time runs after the reconcile. Whether none is left (or the shard
    /// is poisoned: nothing more runs). At most [`DRAIN_BATCHES`] batches, once per step: the clock change then waits,
    /// with every envelope after it, until the rest ran in the next steps (each running one more such drain).
    fn reconcile_before_clock_change(&mut self) -> bool {
        if !self.drained {
            self.drained = true;
            for _ in 0..self.drain_batches {
                if self.poisoned || self.halted || self.shard.reconciles_pending() == 0 {
                    break;
                }
                self.end_step(self.now);
            }
            self.settle();
        }
        self.poisoned || self.shard.reconciles_pending() == 0
    }

    /// Handles one envelope; gives it back when it has to wait (a clock change behind reconcile work).
    fn take(&mut self, envelope: Envelope) -> Option<Envelope> {
        // An admitted envelope gives its place back as it runs; a clock change once it no longer waits (below).
        let waits_for_place = matches!(envelope, Envelope::ClockChange { .. }) && !self.poisoned;
        if Self::admitted(&envelope) && !waits_for_place {
            self.hub.taken(self.index);
        }
        if self.poisoned {
            self.envelope_when_poisoned(envelope);
            return None;
        }
        let now = self.now;
        match envelope {
            Envelope::Enter(entering) => self.enter(*entering, now),
            Envelope::Message(message) => self.handle(message, now),
            Envelope::Exit { session, done } => self.exit(session, done, now),
            Envelope::Saved(answer) => self.saved(answer, now),
            Envelope::Command {
                name,
                args,
                caller,
                line,
                reply,
            } => {
                let id = CommandId(self.next_command);
                self.next_command += 1;
                self.replies.insert(id, reply);
                self.running_line = match caller {
                    CommandCaller::Session(session) => line.map(|line| (session, line)),
                    CommandCaller::Operator => None,
                };
                self.handle(Inbound::Command { id, name, args, caller }, now);
                self.running_line = None;
            }
            Envelope::Inspect(reply) => {
                let _ = reply.send(self.view());
            }
            Envelope::Task(task) => task(self),
            Envelope::GameAnswer {
                session,
                line,
                answer,
                done,
            } => {
                if let Some(held) = self.sessions.get_mut(&session) {
                    held.lines = held.lines.saturating_sub(1);
                    // The move this line asked for waits no longer: it goes after the flush that writes the answer.
                    match &mut held.moving {
                        Moving::AfterSave { line: waits, .. } | Moving::Granted { line: waits, .. }
                            if *waits == Some(line) =>
                        {
                            *waits = None;
                        }
                        _ => {}
                    }
                }
                self.answer_game_line(session, &answer, done);
            }
            // The shard reads time the new way from here on (its time never goes back: a shard frozen while it ran
            // ahead of the freeze stands where it was). What became due runs now, all of it, before the messages
            // queued after the change (an inspection sees it done) and so before a later change moves the time on.
            Envelope::ClockChange { reading, done } => {
                if !self.reconcile_before_clock_change() {
                    return Some(Envelope::ClockChange { reading, done });
                }
                self.hub.taken(self.index);
                if self.poisoned {
                    return None;
                }
                self.reading = reading;
                self.sample();
                self.settling.extend(done);
                // A change into a new day tells it first: the work it made due runs on that day (the daily refill
                // before a drain tick of the day).
                self.check_day();
                self.drain_due();
            }
            // The shard switches now; its reconcile work runs from this step's end on, within its budget per step, and
            // `done` is answered once it ran and was flushed ([`ShardHost::settle`]). A commit still waiting for its
            // work is answered first: the shard runs that work at once before it switches again (D40), and the host
            // waits for one commit at a time.
            Envelope::Content { commit, done } => {
                if !self.committing.is_empty() {
                    self.answer_commits();
                }
                // Production refused the removal of an item definition held here at the commit's admission (D67), and
                // the shard made none since its count (`Inbound::ItemBlock`, PR #12 P3): one found now is a bug (or
                // development, which allows the removal), and stays inert: said loudly.
                let removed = commit.diff.item_stats().removed();
                if !removed.is_empty() {
                    for (item, count) in self.shard.live_items(removed) {
                        if count > 0 {
                            tracing::error!(shard = self.index, %item, count,
                                "live instances of a removed item definition stay inert");
                        }
                    }
                }
                let started = Instant::now();
                self.handle(Inbound::Commit(commit), now);
                if let Some(done) = done
                    && !self.poisoned
                {
                    self.committing.push((done, started.elapsed()));
                }
            }
            Envelope::Halt => self.halted = true,
        }
        None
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
        let Some((save_floor, handed_over)) = self.take_over(session, &mut stored, now) else {
            // Its final state exists only on the busy shard that holds it: the client signs in again once that shard
            // handled the older session's exit.
            outbox.close();
            inbound.close();
            return;
        };
        let record = convert::record(&stored, handed_over.0, handed_over.1);
        let slot = stored.slot;
        let entered = stored.stats;
        let version = stored.save_version;
        self.in_world.insert(character, session);
        self.queues.receivers.insert(session, inbound);
        self.sessions.insert(
            session,
            Held {
                character,
                name: record.name.clone(),
                saves: HeldSaves {
                    sent: version,
                    confirmed: version,
                },
                account,
                slot,
                entered,
                outbox,
                phase: Phase::InWorld,
                role,
                lines: 0,
                refused: false,
                channel,
                codepage: region.codepage(),
                done: None,
                unsaved: false,
                handle,
                moving: Moving::No,
                joins: self.hub.marks_joins(&record.name).then(|| Box::new(JoinWatch::new())),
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
    /// final state exists only there, and the entry is refused (`None`). Otherwise returns the save floor (this
    /// session's versions start above every version the worker took) and the item events of an older session's
    /// state the worker hands over unstored, which this session stores with its own.
    fn take_over(&mut self, session: SessionId, stored: &mut Character, now: GameTime) -> Option<(u64, HandedOver)> {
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
                if self.poisoned {
                    // The older session's exit panicked the shard: nothing here can take the character any more. The
                    // claim the take made is given back, and the entry is refused like one that reaches a poisoned
                    // shard.
                    tracing::warn!(%character, %session, "the shard was poisoned while the older session left: refused");
                    self.hub.release(character, session);
                    return None;
                }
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
        let mut handed_over = (Vec::new(), Vec::new());
        if let Some(newer) = claimed.newer {
            tracing::info!(%character, %session, read = stored.save_version, newer = newer.version,
                stored = claimed.newer_stored, "the character was saved after it was read: it enters as saved");
            stored.stats = newer.snapshot.stats;
            if let Some(looks) = newer.snapshot.looks {
                stored.class = looks.class;
                stored.hair_style = looks.hair_style;
            }
            // The world's snapshots carry every item (`docs/spec/world/saves.md` §4): the state handed over is whole.
            if let Some(items) = newer.snapshot.items {
                stored.items = items;
            }
            if claimed.newer_stored {
                stored.save_version = newer.version;
            } else {
                // Not stored (yet, or ever): its events go with the session that carries its state on.
                handed_over = (
                    convert::pending_events(&newer.snapshot.events, &self.clock),
                    convert::pending_gold_events(&newer.snapshot.gold_events, &self.clock),
                );
            }
        }
        // The record keeps the stored version (0 tells the shard the character was never saved, whatever an older
        // session's saves still in flight took); the floor numbers this session's saves above all of them.
        Some((claimed.floor, handed_over))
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
                SaveOutcome::Durable => Ok(shard::Saved::Stored(answer.stored)),
                // Not written: the newer snapshot holds its state and is answered itself (only a stored version
                // releases a held answer, D141).
                SaveOutcome::Superseded => Ok(shard::Saved::Superseded),
                // Not written: the player is dirty again (its next save is dropped too, and its exit follows).
                SaveOutcome::TakenOver | SaveOutcome::Failed => Err(shard::SaveFailed),
            };
            self.handle(
                Inbound::SaveDone {
                    character: answer.character,
                    session: answer.session,
                    version: answer.version,
                    result,
                },
                now,
            );
        }
        if let Some(held) = self.sessions.get_mut(&answer.session)
            && let Moving::AfterSave { channel, version, line } = held.moving
            && answer.version >= version
        {
            match answer.outcome {
                // Only a save that is written lets the move go (`docs/spec/world/channels.md` §1 step 3).
                SaveOutcome::Durable => {
                    held.moving = Moving::No;
                    self.grant_move(answer.session, channel, line);
                }
                // A newer save replaced it before it was written (the worker answers that at once): the move waits
                // for the newest save sent, which holds the state too and may still fail.
                SaveOutcome::Superseded => {
                    held.moving = Moving::AfterSave {
                        channel,
                        version: version.max(held.saves.sent),
                        line,
                    };
                }
                SaveOutcome::TakenOver | SaveOutcome::Failed => {
                    held.moving = Moving::No;
                    tracing::warn!(session = %answer.session, character = %answer.character, %channel, version,
                        outcome = ?answer.outcome, "the save before a channel move was not written: the move is cancelled");
                }
            }
        }
        let Some(held) = self.sessions.get_mut(&answer.session) else {
            return;
        };
        if answer.outcome == SaveOutcome::Durable {
            held.saves.confirmed = held.saves.confirmed.max(answer.stored);
        }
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
                session: _,
                snapshot,
                version,
            } => {
                let Some(&session) = self.in_world.get(&character) else {
                    tracing::error!(shard = self.index, %character, version, "a save of a character the host does not hold");
                    return;
                };
                let Some(held) = self.sessions.get_mut(&session) else {
                    return;
                };
                held.saves.sent = held.saves.sent.max(version);
                self.hub.saves.submit(SaveJob {
                    shard: self.index,
                    session,
                    account: held.account,
                    slot: held.slot,
                    version,
                    snapshot: convert::snapshot(character, &held.entered, snapshot, &self.clock),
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
                    // Sent after the step's flush.
                    self.answered.push((reply, result));
                }
            }
            Outbound::Fault(report) => {
                tracing::error!(shard = self.index, system = report.system, during = report.during,
                    message = %report.message, instance = ?report.instance, players = report.players,
                    "a fault was contained");
            }
            Outbound::SaveJoint { saves, id } => {
                let [first, second] = *saves;
                match (self.save_job(first), self.save_job(second)) {
                    (Some(first), Some(second)) => self.hub.saves.submit_joint([first, second]),
                    _ => tracing::error!(
                        shard = self.index,
                        joint = id.0,
                        "a joint save of a character the host does not hold"
                    ),
                }
            }
            Outbound::SaveWith { save, realm, op_id } => match self.save_job(*save) {
                Some(job) => self.hub.saves.submit_with(job, op_id, convert::realm_write(&realm)),
                None => {
                    tracing::error!(shard = self.index, %op_id, "a save with realm rows of a character the host does not hold");
                    self.hub.realm.write_done(op_id, realm::WriteResult::Abandoned);
                }
            },
            Outbound::Abandoned { op_id } => {
                tracing::debug!(shard = self.index, %op_id, "a reserved operation was not saved: released");
                self.hub.realm.write_done(op_id, realm::WriteResult::Abandoned);
            }
            Outbound::Realm { request } => {
                let shard = u16::try_from(self.index).unwrap_or(u16::MAX);
                if let Err(request) = self.hub.realm.request(shard, request) {
                    tracing::warn!(shard = self.index, "the realm's inbox is full: a request was refused");
                    if let Some(answer) = crate::realm_host::busy(&request) {
                        let _ = self.hub.send(self.index, Envelope::Message(Inbound::Realm(answer)));
                    }
                }
            }
            Outbound::Stopped => self.hub.set_state(self.index, ShardState::Stopped),
            Outbound::ItemIds { count } => match &self.item_ids {
                Some(blocks) => blocks.reserve(self.index, count),
                None => tracing::debug!(shard = self.index, "no item numbers to reserve here"),
            },
        }
    }

    /// A save part as the worker takes it (the [`Outbound::Save`] branch's conversion); `None` when the host does not
    /// hold its character.
    fn save_job(&mut self, part: shard::SavePart) -> Option<SaveJob> {
        let shard::SavePart {
            character,
            snapshot,
            version,
            ..
        } = part;
        let session = *self.in_world.get(&character)?;
        let held = self.sessions.get_mut(&session)?;
        held.saves.sent = held.saves.sent.max(version);
        Some(SaveJob {
            shard: self.index,
            session,
            account: held.account,
            slot: held.slot,
            version,
            snapshot: convert::snapshot(character, &held.entered, snapshot, &self.clock),
        })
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
        // Asked for by the player's own `$` line: the move waits for that line's answer too (not for its other lines,
        // nor for anything that could wait for the move).
        let line = self
            .running_line
            .filter(|&(caller, _)| caller == session)
            .map(|(_, line)| line);
        match after_save {
            Some(version) => held.moving = Moving::AfterSave { channel, version, line },
            None => self.grant_move(session, channel, line),
        }
    }

    /// The save before a move is written (or there was none): the lobby grants the session a ticket for `channel`, and
    /// the connection ends after this step's output with `mz` and `it` (or, while `line`, the player's own line that
    /// asked for the move, is not answered, after the flush that writes its answer). A target that stopped taking
    /// characters, or a session the lobby no longer has in the world, cancels the move; the player stays.
    fn grant_move(&mut self, session: SessionId, channel: ChannelId, line: Option<u64>) {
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
        held.moving = Moving::Granted { address, line };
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
            now: self.now,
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
        self.queues.refused.clear();
        self.in_world.clear();
        self.replies.clear();
        self.answered.clear();
        self.line_dones.clear();
        self.flushed_answers.clear();
        self.settling.clear();
        self.committing.clear();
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
            | Envelope::Task(_)
            | Envelope::GameAnswer { .. }
            | Envelope::ClockChange { .. }
            | Envelope::Content { .. } => {}
        }
    }

    /// The thread ends: exits still waiting for a final save complete now (the stop's deadline passed), so the lobby
    /// does not report them as dropped.
    fn finish(&mut self) {
        // A commit taken in the thread's last step (with the stop and the halt) is answered once its reconcile is done:
        // the stop dropped what was queued as stale. A thread halted without the stop (a runtime dropped without
        // `shutdown`) still has work queued: its commit is dropped, and reported `gone`, not settled.
        if !self.poisoned && !self.committing.is_empty() && self.shard.reconciles_pending() == 0 {
            self.answer_commits();
        }
        self.committing.clear();
        // A write still running (a `record.stop` just before the end) gets its time; a recording it could not write,
        // and one still running, get a last try here. Until the slot hears it ended, the runtime's stop waits for this
        // (`docs/spec/toolkit/recorder.md` §5).
        let kept = self.recording_slot.last(LAST_WRITE_WAIT);
        let mut lost = 0;
        for recording in [kept, self.shard.stop_recording().map(Box::new)].into_iter().flatten() {
            match (self.writer)(&self.recordings, &recording) {
                Ok(path) => {
                    tracing::info!(shard = self.index, path = %path.display(), "a recording was written as the shard ended");
                }
                Err(error) => {
                    lost += 1;
                    tracing::error!(shard = self.index, %error, "a recording was lost: its file could not be written");
                }
            }
        }
        self.recording_slot.ended(lost);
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

/// The two packets of a granted channel move: where to reconnect (`mz`, with the slot the client names in `DAC`),
/// then how to show it (`it 3`, as the reference server's channel change event; `docs/spec/world/channels.md` §2).
/// The simulator sends the same.
#[must_use]
pub fn channel_move_packets(address: SocketAddrV4, slot: CharacterSlot) -> [String; 2] {
    let ip = address.ip().to_string();
    let mut moved = String::new();
    proto::encode_into(
        &ChannelMove {
            address: &ip,
            port: address.port(),
            slot,
        },
        &mut moved,
    );
    let mut travel = String::new();
    proto::encode_into(
        &ChannelTravel {
            mode: Travel::ToPortAlveus,
        },
        &mut travel,
    );
    [moved, travel]
}
