//! The host's commands: their state lives on the shard threads but outside the shards' worlds (sessions, captures)
//! or in the runtime (the clock, the content). Each runs on the network runtime and asks the shard threads for what
//! it needs (`Hub::ask`). `docs/spec/toolkit/commands.md`.

use super::world::role_name;
use crate::capture::{Capture, Captured};
use crate::host::{Phase, ShardHost};
use crate::hub::Answer;
use crate::runtime::{RuntimeError, Shared};
use content::Destination;
use control::{Availability, CommandsBuilder, HostCall, HostFuture, HostSpec};
use game_api::{Access, Args, CommandError, Param, ParamKind, Role};
use game_api::{ChatForm, ChatList};
use ids::MapId;
use packets::chat::CommandLine;
use serde_json::{Value, json};
use shard::Inbound;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use world::{Lifecycle, SessionId};

/// Who registers these commands.
const OWNER: &str = "runtime";

/// The longest `wait.packet` wait.
const MAX_WAIT_MS: u64 = 60_000;

/// The `wait.packet` wait when none is given.
const DEFAULT_WAIT_MS: u64 = 5_000;

/// The longest `time.advance` step: a day. The scenario runner refuses longer steps in both modes with it.
pub const MAX_ADVANCE_MS: u64 = 86_400_000;

const PLAYER: Param = Param::required("player", ParamKind::Player, "the character's name");

/// Adds the host's commands.
pub(crate) fn register_host(shared: &Arc<Shared>, commands: &mut CommandsBuilder) {
    let read = |role| Access {
        role,
        changes_state: false,
    };
    let write = |role| Access {
        role,
        changes_state: true,
    };
    host(
        commands,
        shared,
        spec(
            "sessions.list",
            &["sessions"],
            "The sessions in the world, by shard: session, account, character, channel, in the world or leaving (and the \
         final save it waits for), the save state, the bytes waiting in its output queue, whether it is captured.",
            &[],
            read(Role::GameMaster),
            Availability::Always,
        )
        .with_chat(ChatForm::List(ChatList::new(
            "#{session} {name} (account {account}) ch {channel}, {state}, save v{save.version}[ (confirmed \
             v{save.confirmed})][, dirty: {save.dirty:yesno}]",
            "No session.",
        ))),
        sessions_list,
    );
    host(
        commands,
        shared,
        spec(
            "map.inspect",
            &["mapinfo"],
            "One map: its definition (grid size, walkable cells, flags, music, name), its portals, and its open \
         instances on every channel.",
            const { &[Param::required("map", ParamKind::Integer, "the map")] },
            read(Role::GameMaster),
            Availability::Always,
        ),
        map_inspect,
    );
    host(
        commands,
        shared,
        spec(
            "packets.capture",
            &["capture"],
            "Captures a player's packets both ways, as text, in a buffer of the last 1024 lines: `start` (keeps a \
         running capture), `read` (the lines after `after`, by number; the default), `stop`.",
            const {
                &[
                    PLAYER,
                    Param::optional(
                        "action",
                        ParamKind::Choice(&["start", "read", "stop"]),
                        "start, read (default) or stop",
                    ),
                    Param::optional("after", ParamKind::Integer, "read: only the lines numbered above it"),
                ]
            },
            read(Role::Administrator),
            Availability::Always,
        ),
        packets_capture,
    );
    host(
        commands,
        shared,
        spec(
            "packets.inject",
            &["inject"],
            "Handles a line as if the player had sent it (`in`), or sends it to the player's client (`out`).",
            const {
                &[
                    PLAYER,
                    Param::required(
                        "direction",
                        ParamKind::Choice(&["in", "out"]),
                        "in: from the client; out: to it",
                    ),
                    Param::required("line", ParamKind::Text, "the packet, header first"),
                ]
            },
            write(Role::Administrator),
            Availability::Development,
        ),
        packets_inject,
    );
    host(
        commands,
        shared,
        spec(
            "packets.mark_joins",
            &[],
            "For the scenario runner: from the character's next entry into the world on, each of its map joins is \
         followed by a `scenario_join_end` line, after the output of the step that joined it (`on`, the default); or \
         no longer (`off`, at once).",
            const {
                &[
                    PLAYER,
                    Param::optional("state", ParamKind::Choice(&["on", "off"]), "on (default) or off"),
                ]
            },
            write(Role::Administrator),
            Availability::Development,
        ),
        packets_mark_joins,
    );
    host(
        commands,
        shared,
        spec(
            "wait.packet",
            &[],
            "Waits until the player is sent a packet with this header and answers it. Without `after`, only a packet \
         sent from now on; with it, the first captured above that number (from packets.capture or an earlier wait). \
         Starts a capture of the player if none runs.",
            const {
                &[
                    PLAYER,
                    Param::required("header", ParamKind::Word, "the packet's header"),
                    Param::optional(
                        "timeout_ms",
                        ParamKind::Integer,
                        "how long to wait, at most 60000 (default 5000)",
                    ),
                    Param::optional("after", ParamKind::Integer, "a capture's line number"),
                ]
            },
            read(Role::Administrator),
            Availability::Always,
        ),
        wait_packet,
    );
    host(
        commands,
        shared,
        spec(
            "time.freeze",
            &[],
            "Freezes the world's clock (`on`, the default): time moves only with time.advance; or lets it run on \
         (`off`) from where it stands.",
            const {
                &[Param::optional(
                    "state",
                    ParamKind::Choice(&["on", "off"]),
                    "on (default) or off",
                )]
            },
            write(Role::Administrator),
            Availability::Development,
        ),
        time_freeze,
    );
    host(
        commands,
        shared,
        spec(
            "time.advance",
            &[],
            "Moves a frozen clock forward; every shard runs what became due (timers, saves, map wind-downs) before the \
         answer.",
            const { &[Param::required("ms", ParamKind::Integer, "milliseconds, 0 to 86400000")] },
            write(Role::Administrator),
            Availability::Development,
        ),
        time_advance,
    );
}

pub(crate) const fn spec(
    name: &'static str,
    aliases: &'static [&'static str],
    summary: &'static str,
    params: &'static [Param],
    access: Access,
    availability: Availability,
) -> HostSpec {
    HostSpec {
        name,
        aliases,
        summary,
        params,
        access,
        availability,
        chat: ChatForm::Generic,
    }
}

/// Registers a host command whose handler is an async function of the shared state and its keyed arguments.
pub(super) fn host<F, Fut>(commands: &mut CommandsBuilder, shared: &Arc<Shared>, spec: HostSpec, run: F)
where
    F: Fn(Arc<Shared>, String) -> Fut + Send + Sync + 'static,
    Fut: Future<Output = Result<Value, CommandError>> + Send + 'static,
{
    let shared = Arc::clone(shared);
    let handler = move |call: HostCall| -> HostFuture {
        let answer = run(Arc::clone(&shared), call.args);
        Box::pin(async move { answer.await.map(|value| value.to_string()) })
    };
    commands.host(OWNER, spec, Arc::new(handler));
}

fn unavailable(error: RuntimeError) -> CommandError {
    match error {
        RuntimeError::Busy => CommandError::Refused("a shard is busy; try again"),
        _ => CommandError::Refused("a shard is gone"),
    }
}

/// Runs `task` on every shard thread, in shard order.
pub(super) async fn on_every_shard<T: Send + 'static>(
    shared: &Shared,
    task: impl Fn(&mut ShardHost) -> T + Clone + Send + 'static,
) -> Result<Vec<T>, CommandError> {
    let mut answers = Vec::with_capacity(shared.hub.shards.len());
    for shard in 0..shared.hub.shards.len() {
        answers.push(shared.hub.ask(shard, task.clone()).await.map_err(unavailable)?);
    }
    Ok(answers)
}

/// Runs `task` on the shard thread that holds the player named `name`, with its session: each shard in turn looks
/// for the player and hands `task` back when it does not hold it.
async fn on_player<T: Send + 'static, F>(shared: &Shared, name: &str, task: F) -> Result<T, CommandError>
where
    F: FnOnce(&mut ShardHost, SessionId) -> T + Send + 'static,
{
    on_player_when(shared, name, Answer::AtOnce, task).await
}

/// [`on_player`], answered `when` says (after the flush of the step the task ran in, for a task with an effect).
async fn on_player_when<T: Send + 'static, F>(
    shared: &Shared,
    name: &str,
    when: Answer,
    task: F,
) -> Result<T, CommandError>
where
    F: FnOnce(&mut ShardHost, SessionId) -> T + Send + 'static,
{
    let name: Arc<str> = name.into();
    let mut task = task;
    for shard in 0..shared.hub.shards.len() {
        let name = Arc::clone(&name);
        let found = shared
            .hub
            .ask_when(shard, when, move |host| match host.session_named(&name) {
                Some(session) => Ok(task(host, session)),
                None => Err(task),
            })
            .await
            .map_err(unavailable)?;
        match found {
            Ok(found) => return Ok(found),
            Err(back) => task = back,
        }
    }
    Err(CommandError::NotFound("player"))
}

impl ShardHost {
    /// The session of the player named `name` on this shard, in the world.
    fn session_named(&self, name: &str) -> Option<SessionId> {
        let (_, player) = self
            .shard
            .world()
            .players()
            .find(|(_, p)| p.name.eq_ignore_ascii_case(name))?;
        let session = player.session();
        self.sessions
            .get(&session)
            .filter(|held| held.phase == Phase::InWorld)
            .map(|_| session)
    }

    fn sessions_json(&self) -> Vec<Value> {
        let world = self.shard.world();
        let mut sessions: Vec<(&SessionId, _)> = self.sessions.iter().collect();
        sessions.sort_by_key(|(session, _)| **session);
        sessions
            .into_iter()
            .map(|(&session, held)| {
                let player = world.player_by_session(session).and_then(|key| world.player(key));
                let (state, final_save) = match held.phase {
                    Phase::InWorld => ("in_world", None),
                    Phase::Left { final_save } => ("leaving", final_save),
                };
                // A leaving session's player is out of the world's table: the host's record says what it knew last
                // (the final save took everything that changed, so nothing is dirty).
                let save = player.map_or_else(
                    || json!({ "version": held.saves.sent, "confirmed": held.saves.confirmed, "dirty": false }),
                    |p| {
                        let save = p.save();
                        json!({ "version": save.version, "confirmed": save.confirmed, "dirty": save.dirty })
                    },
                );
                json!({
                    "session": session.get(),
                    "shard": self.index,
                    "account": held.account.get(),
                    "character": held.character.get(),
                    "name": &*held.name,
                    "channel": held.channel.get(),
                    "role": role_name(held.role),
                    "state": state,
                    "final_save": final_save,
                    "save": save,
                    "queued_bytes": held.outbox.queued(),
                    "captured": self.queues.captures.contains_key(&session),
                })
            })
            .collect()
    }

    fn instances_of(&self, map: MapId) -> Vec<Value> {
        self.shard
            .world()
            .instances()
            .filter(|(_, instance)| instance.map() == map)
            .map(|(id, instance)| {
                let state = match instance.lifecycle() {
                    Lifecycle::Active => "active",
                    Lifecycle::Warm { .. } => "warm",
                };
                json!({
                    "channel": instance.channel().get(),
                    "instance": id.to_string(),
                    "players": instance.players().len(),
                    "state": state,
                })
            })
            .collect()
    }

    /// The capture of `session`, started if none runs.
    fn capture(&mut self, session: SessionId) -> Option<&mut Capture> {
        let codepage = self.sessions.get(&session)?.codepage;
        Some(
            self.queues
                .captures
                .entry(session)
                .or_insert_with(|| Capture::new(codepage)),
        )
    }
}

fn usage(text: &'static str) -> impl Fn(game_api::BadArg) -> CommandError {
    move |_| CommandError::Usage(text)
}

async fn sessions_list(shared: Arc<Shared>, _: String) -> Result<Value, CommandError> {
    let shards = on_every_shard(&shared, |host| host.sessions_json()).await?;
    Ok(Value::Array(shards.into_iter().flatten().collect()))
}

async fn map_inspect(shared: Arc<Shared>, args: String) -> Result<Value, CommandError> {
    let id = MapId::new(
        Args::new(&args)
            .required_number::<u16>("map")
            .map_err(usage("map.inspect <map>"))?,
    );
    let definition = {
        // Read at use (`ReadAtUse`): the version the world runs now, not one kept since the start.
        let content = shared.content();
        let view = content.view::<super::HostReads>();
        let (Some(map), Some(grid), Some(client_map)) = (view.map(id), view.grid(id), view.client_map(id)) else {
            return Err(CommandError::NotFound("map"));
        };
        let walkable = grid
            .cells()
            .iter()
            .filter(|&&cell| content::CellFlags::new(cell).is_walkable())
            .count();
        let portals: Vec<Value> = view
            .portals_on(id)
            .map(|portal| {
                let (to_map, to) = match portal.destination() {
                    Destination::Cell { map, cell } => (map, Some([cell.x, cell.y])),
                    Destination::Random { map } => (map, None),
                };
                json!({
                    "id": portal.id().get(),
                    "x": portal.cell().x,
                    "y": portal.cell().y,
                    "to_map": to_map.get(),
                    "to": to,
                    "type": portal.kind().code(),
                    "disabled": portal.is_disabled(),
                })
            })
            .collect();
        json!({
            "map": id.get(),
            "client_map": client_map.get(),
            "name_id": map.name_id(),
            "music": map.music(),
            "base": map.flags().is_base(),
            "width": grid.width(),
            "height": grid.height(),
            "walkable_cells": walkable,
            "portals": portals,
        })
    };
    let instances = on_every_shard(&shared, move |host| host.instances_of(id)).await?;
    let mut answer = definition;
    if let Value::Object(answer) = &mut answer {
        answer.insert(
            "instances".into(),
            Value::Array(instances.into_iter().flatten().collect()),
        );
    }
    Ok(answer)
}

const CAPTURE_USAGE: &str = "packets.capture <player> [start|read|stop] [<after>]";

async fn packets_capture(shared: Arc<Shared>, args: String) -> Result<Value, CommandError> {
    let args = Args::new(&args);
    let name = args.required("player").map_err(usage(CAPTURE_USAGE))?.to_owned();
    let action = args.get("action").unwrap_or("read").to_owned();
    let after = args.number::<u64>("after").map_err(usage(CAPTURE_USAGE))?.unwrap_or(0);
    let answer = on_player(&shared, &name, move |host, session| match action.as_str() {
        "start" => host
            .capture(session)
            .map(|capture| json!({ "capturing": true, "last": capture.last() })),
        "stop" => Some(json!({ "capturing": false, "stopped": host.queues.captures.remove(&session).is_some() })),
        _ => host.queues.captures.get(&session).map(|capture| {
            let lines: Vec<Value> = capture.since(after).map(Captured::to_json).collect();
            json!({ "capturing": true, "last": capture.last(), "lines": lines })
        }),
    })
    .await?;
    let mut answer = answer.ok_or(CommandError::Refused(
        "the player is not captured: start a capture first",
    ))?;
    if let Value::Object(object) = &mut answer {
        object.insert("player".into(), Value::String(name));
    }
    Ok(answer)
}

const MARK_JOINS_USAGE: &str = "packets.mark_joins <player> [on|off]";

/// `packets.mark_joins`: the ends of a character's map joins are marked from its next entry on (it need not be in the
/// world; `docs/spec/toolkit/scenarios.md` §2); `off` also stops the marks of its session in the world now.
async fn packets_mark_joins(shared: Arc<Shared>, args: String) -> Result<Value, CommandError> {
    let args = Args::new(&args);
    let name: Arc<str> = args.required("player").map_err(usage(MARK_JOINS_USAGE))?.into();
    let marked = match args.get("state").unwrap_or("on") {
        "on" => true,
        "off" => false,
        _ => return Err(CommandError::Usage(MARK_JOINS_USAGE)),
    };
    shared.hub.mark_joins(&name, marked);
    if !marked {
        let held = Arc::clone(&name);
        on_every_shard(&shared, move |host| {
            for session in host.sessions.values_mut() {
                if session.name.eq_ignore_ascii_case(&held) {
                    session.joins = None;
                }
            }
        })
        .await?;
    }
    Ok(json!({ "player": &*name, "marked": marked }))
}

const INJECT_USAGE: &str = "packets.inject <player> <in|out> <line>";

async fn packets_inject(shared: Arc<Shared>, args: String) -> Result<Value, CommandError> {
    let args = Args::new(&args);
    let name = args.required("player").map_err(usage(INJECT_USAGE))?.to_owned();
    let inbound = match args.required("direction").map_err(usage(INJECT_USAGE))? {
        "in" => true,
        "out" => false,
        _ => return Err(CommandError::Usage(INJECT_USAGE)),
    };
    let line: Box<str> = args.required("line").map_err(usage(INJECT_USAGE))?.into();
    if line.is_empty() || line.contains(['\n', '\r']) {
        return Err(CommandError::Usage(INJECT_USAGE));
    }
    // A `$` line, read as the session's queue reads it, runs later on the command front end: the answer waits for
    // its answer in the chat, written after the flush of the step that took it back (council L4).
    let (done, answered) = if inbound && CommandLine::is_command(game_api::header_of(&line)) {
        let (done, answered) = tokio::sync::oneshot::channel();
        (Some(done), Some(answered))
    } else {
        (None, None)
    };
    // Answered after the flush of the step that handled the line: its effect (an answer to the client, a capture's
    // lines) is in the connection's queue before the answer leaves (council J12, as G8 for commands).
    let sent = on_player_when(&shared, &name, Answer::AfterFlush, move |host, session| {
        if inbound {
            // Read after whatever the session's queue holds, by the same path as the client's lines.
            host.queues.injected.push((session, line, done));
            let now = host.task_time();
            host.handle(Inbound::Packets { session }, now);
            true
        } else {
            host.send_text(session, &line)
        }
    })
    .await?;
    let mut answer = json!({ "player": name, "direction": if inbound { "in" } else { "out" }, "sent": sent });
    if let Some(answered) = answered {
        // Bounded by the longest command (a `wait.*` of 60 s) and some; never answered: the player left, the line was
        // dropped, or the shard failed.
        let answered = tokio::time::timeout(Duration::from_millis(MAX_WAIT_MS + 5_000), answered)
            .await
            .is_ok_and(|done| done.unwrap_or(false));
        answer["answered"] = Value::Bool(answered);
    }
    Ok(answer)
}

const WAIT_USAGE: &str = "wait.packet <player> <header> [<timeout_ms>] [<after>]";

async fn wait_packet(shared: Arc<Shared>, args: String) -> Result<Value, CommandError> {
    let args = Args::new(&args);
    let name = args.required("player").map_err(usage(WAIT_USAGE))?.to_owned();
    let header: Box<str> = args.required("header").map_err(usage(WAIT_USAGE))?.into();
    let timeout = args
        .number::<u64>("timeout_ms")
        .map_err(usage(WAIT_USAGE))?
        .unwrap_or(DEFAULT_WAIT_MS);
    if timeout > MAX_WAIT_MS {
        return Err(CommandError::Usage(WAIT_USAGE));
    }
    let after = args.number::<u64>("after").map_err(usage(WAIT_USAGE))?;
    let (reply, answer) = tokio::sync::oneshot::channel();
    let registered = on_player(&shared, &name, move |host, session| {
        let capture = host.capture(session)?;
        let after = after.unwrap_or_else(|| capture.last());
        Some(capture.wait(&header, after, reply).is_ok())
    })
    .await?;
    match registered {
        Some(true) => {}
        Some(false) => return Err(CommandError::Refused("too many waits on this player at once")),
        None => return Err(CommandError::NotFound("player")),
    }
    match tokio::time::timeout(Duration::from_millis(timeout), answer).await {
        Ok(Ok(line)) => Ok(line.to_json()),
        Ok(Err(_)) => Err(CommandError::Refused(
            "the player left the world, or its capture stopped",
        )),
        Err(_) => Err(CommandError::Refused("no such packet in time")),
    }
}

/// What `time.advance` answers on a running clock: refused before anything changed.
pub const CLOCK_RUNS: &str = "the clock runs: freeze it first (time.freeze)";

/// What a clock command answers when a shard has no room for the change: refused before anything changed (no shard
/// took it).
pub const CLOCK_BUSY: &str = "a shard is busy: try again";

/// What a clock command answers when the clock did not change.
fn clock_error(error: RuntimeError) -> CommandError {
    match error {
        RuntimeError::RealClock => CommandError::Refused(CLOCK_RUNS),
        _ => CommandError::Refused(CLOCK_BUSY),
    }
}

/// What a clock command answers when a shard did not settle after the change (the simulator's scenarios answer it
/// too, `docs/spec/toolkit/scenarios.md` §2).
pub const UNSETTLED: &str = "the clock changed, but a shard did not settle: work is still due after the change (a timer \
                             that keeps scheduling itself at no delay?); see the log";

/// What a clock command answers when the clock changed but a shard did not run the change, or did not settle.
fn not_settled(error: RuntimeError) -> CommandError {
    match error {
        RuntimeError::Unsettled => CommandError::Refused(UNSETTLED),
        _ => CommandError::Refused("the clock changed, but a shard is gone or poisoned and did not run the change"),
    }
}

async fn time_freeze(shared: Arc<Shared>, args: String) -> Result<Value, CommandError> {
    let frozen = Args::new(&args).get("state").unwrap_or("on") != "off";
    let changed = shared.set_frozen(frozen).map_err(clock_error)?;
    // Every shard took the change (and ran what was due by then) before the answer.
    let now = changed.settled().await.map_err(not_settled)?;
    Ok(json!({ "frozen": frozen, "now_ms": now.as_millis() }))
}

async fn time_advance(shared: Arc<Shared>, args: String) -> Result<Value, CommandError> {
    let ms = Args::new(&args)
        .required_number::<u64>("ms")
        .map_err(usage("time.advance <ms>"))?;
    if ms > MAX_ADVANCE_MS {
        return Err(CommandError::Usage("time.advance <ms> (at most 86400000)"));
    }
    let changed = shared.advance_clock(ms).map_err(clock_error)?;
    // Everything that became due has run on every shard, and its output is flushed, before the answer.
    let now = changed.settled().await.map_err(not_settled)?;
    Ok(json!({ "now_ms": now.as_millis() }))
}
