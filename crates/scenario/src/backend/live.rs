//! [`LiveBackend`]: a script's world on a running dev server: the headless client over TCP, the world's commands, the
//! clock and the fixtures through MCP (`docs/spec/toolkit/scenarios.md` §3).

use super::{Applied, Backend, ClientId, Entered, Mode, Setup};
use crate::cancel;
use crate::error::Error;
use crate::fixture::Fixture;
use crate::shapes::header_of;
use control::client::McpClient;
use control::http::Token;
use packets::channel::ChannelMove;
use packets::world::character::CharacterInfo;
use proto::Packet;
use proto::channel::SessionKey;
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, VecDeque};
use std::future::Future;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use testkit::client::{self, ChannelClient, ClientError, Granted, LoginAnswer};
use tokio::runtime::Runtime;

/// How long a client waits for the world to put it on its map after `game_start`.
const ENTRY_WAIT: Duration = Duration::from_secs(10);
/// How long a client that leaves waits for the world to let its session go (final save included).
const LEAVE_WAIT: Duration = Duration::from_secs(15);
/// How often the world's sessions are looked at while waiting.
const POLL: Duration = Duration::from_millis(20);
/// How long an MCP call may take: the longest `wait.*` wait and some, as `server control`.
const MCP_TIMEOUT: Duration = Duration::from_secs(75);
/// How long the saves a clock advance caused may take to be answered.
const SAVE_WAIT: Duration = Duration::from_secs(15);
/// How long a packet line may take to be written to the connection, or the connection to close.
const SEND_WAIT: Duration = Duration::from_secs(10);

/// How long a content change waits for another one to end (a dev server's watcher, another operator's): the content
/// service runs one at a time and refuses the others at once (`runtime::content_answers::CONTENT_BUSY`).
const CONTENT_BUSY_WAIT: Duration = Duration::from_secs(15);

/// Whether a content command's error says another content change runs: worth a retry.
#[must_use]
pub fn content_busy(message: &str) -> bool {
    message
        == control::CallError::Command(game_api::CommandError::Refused(runtime::content_answers::CONTENT_BUSY))
            .to_string()
}

/// The content commands (by their dotted names) that change the content, the overlay or the staged plan: a script that
/// ran one leaves the server's content as the folder has it, and no plan staged, when it ends.
fn changes_content(name: &str) -> bool {
    matches!(
        name,
        "content.overlay" | "content.plan" | "content.apply" | "content.rollback"
    )
}

/// Whether a client's line is a `$` command that may change the content: its name or alias read as the game front end
/// reads it (the word after `$`, up to a space or `^`). Such a line is undone at the end of the run like the MCP call.
fn line_changes_content(line: &str) -> bool {
    let Some(line) = line.strip_prefix('$') else {
        return false;
    };
    let name = line.split_once([' ', '^']).map_or(line, |(name, _)| name);
    changes_content(super::command_name(name).unwrap_or(name))
}

/// The content commands (by their dotted names) the service runs one at a time.
fn reloads(name: &str) -> bool {
    matches!(name, "content.plan" | "content.apply" | "content.rollback")
}

/// What MCP answers when the shard that would run a command has no room in its inbox: worth a retry.
fn is_busy(message: &str) -> bool {
    message == control::CallError::Unavailable(control::DispatchError::Busy).to_string()
}

/// Whether a clock command's error says it was refused before it changed anything: no such command (a production
/// server), not allowed, arguments that do not read, a clock that runs (`time.advance`), a shard without room for the
/// change. Any other error may come after the change reached some shards (one gone or not settled after it):
/// the caller undoes it.
#[must_use]
pub fn refused_before_change(message: &str) -> bool {
    use control::CallError;
    use game_api::CommandError;
    let refused = |error: CallError| message == error.to_string();
    refused(CallError::Unknown)
        || refused(CallError::Forbidden)
        || refused(CallError::Command(CommandError::Refused(runtime::CLOCK_BUSY)))
        || refused(CallError::Command(CommandError::Refused(runtime::CLOCK_RUNS)))
        // `CallError::Args`: the reason, then the command's usage.
        || message.contains("; usage: ")
}

/// Whether a `time.advance` error says the clock runs: the one answer of the start's probe that lets it freeze the
/// clock (and so let it run again at the end).
#[must_use]
pub fn clock_runs(message: &str) -> bool {
    message == control::CallError::Command(game_api::CommandError::Refused(runtime::CLOCK_RUNS)).to_string()
}

/// What `player.inspect` answers when no shard holds the player.
fn is_no_player(message: &str) -> bool {
    message == control::CallError::Command(game_api::CommandError::NotFound("player")).to_string()
}

/// A running dev server, shared by the scenarios of one run: its login address and its MCP endpoint. The world's
/// clock is frozen while they run, so time moves only when a script says (`time.advance`), as in the simulator.
#[derive(Debug)]
pub struct LiveServer {
    login: SocketAddr,
    mcp: McpClient,
    /// MCP's address and token, for a call cut short by a run's deadline.
    mcp_addr: SocketAddr,
    token: Token,
    /// Whether the clock ran before the run froze it (it runs again at [`LiveServer::release`]).
    thaw: bool,
}

impl LiveServer {
    /// Connects to the server whose login listens on `login` and MCP on `mcp` (with `token`), and freezes its clock
    /// if it runs: a probe (`time.advance 0`) tells, and any answer of it but a frozen clock's or a running one's
    /// ([`clock_runs`]) ends the start without touching the clock.
    /// Both calls end when a signal stops the run ([`Error::Interrupted`]); a freeze that may have changed something
    /// on the server (cut short by the signal or a lost answer, or an error the command reports after it acted: a
    /// shard gone or not settled after the clock changed) is undone: the clock is let go as at
    /// [`LiveServer::release`], which the first signal does not cut. Only an error the command reports before it acts
    /// ([`refused_before_change`]) leaves the clock alone.
    ///
    /// # Errors
    /// [`Error`] when MCP does not answer or the clock cannot be frozen (a production server: `time.*` and
    /// `fixture.apply` exist in development mode only, decision D32); [`Error::Undo`] when the clock may be left
    /// frozen.
    pub fn connect(login: SocketAddr, mcp: SocketAddr, token: Token) -> Result<Self, Error> {
        let mut server = Self {
            login,
            mcp: McpClient::new(mcp, token.clone(), MCP_TIMEOUT),
            mcp_addr: mcp,
            token,
            thaw: false,
        };
        let start = server.mcp.clone().cancelled_by(&cancel::CANCELLED);
        let interrupted = |error: Error| if cancel::requested() { Error::Interrupted } else { error };
        // Advancing by nothing works on a frozen clock and is refused on a running one: it tells which this is. Only
        // that refusal says the clock runs; any other error (a shard gone or poisoned, a production server) says
        // nothing of it, so the start ends and leaves the clock as it is (council B S3: a frozen server with a
        // poisoned shard was frozen again, then let run at the end).
        let probe = start
            .call("time.advance", object(json!({ "ms": 0 })))
            .map_err(|error| interrupted(error.into()))?;
        if !probe.is_error {
            return Ok(server);
        }
        if !clock_runs(&probe.text) {
            return Err(Error::Command {
                name: "time.advance".into(),
                message: probe.text,
            });
        }
        server.thaw = true;
        match answer(&start, "time.freeze", object(json!({ "state": "on" }))) {
            Ok(_) => Ok(server),
            // Refused before it acted: the clock runs as before.
            Err(Error::Command { name, message }) if refused_before_change(&message) => {
                Err(Error::Command { name, message })
            }
            Err(error) => {
                let error = interrupted(error);
                match server.release() {
                    Ok(()) => Err(error),
                    Err(undo) => Err(Error::Undo {
                        error: Box::new(error),
                        undo: Box::new(undo),
                    }),
                }
            }
        }
    }

    /// Lets the clock run again if the run froze it.
    ///
    /// # Errors
    /// [`Error`] when MCP does not answer.
    pub fn release(&self) -> Result<(), Error> {
        if self.thaw {
            answer(&self.mcp, "time.freeze", object(json!({ "state": "off" })))?;
        }
        Ok(())
    }

    /// Runs a command, waiting at most until `until` (the whole call: connecting, writing and reading). `cut`: `until`
    /// is the run's deadline, so a call it cuts (or one asked for after it) fails with the run's time-limit error, not
    /// an I/O one. `cancellable`: a script's call, which a signal stops ([`Error::Interrupted`]); a teardown's is not.
    fn command(
        &self,
        name: &str,
        args: Map<String, Value>,
        until: Instant,
        cut: bool,
        cancellable: bool,
    ) -> Result<Value, Error> {
        if cancellable && cancel::requested() {
            return Err(Error::Interrupted);
        }
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(if cut {
                Error::OutOfTime
            } else {
                Error::Mcp(control::client::ClientError::Io(std::io::ErrorKind::TimedOut.into()))
            });
        }
        let mut mcp = McpClient::new(self.mcp_addr, self.token.clone(), left.min(MCP_TIMEOUT));
        if cancellable {
            mcp = mcp.cancelled_by(&cancel::CANCELLED);
        }
        match answer(&mcp, name, args) {
            Err(Error::Mcp(_)) if cancellable && cancel::requested() => Err(Error::Interrupted),
            Err(Error::Mcp(_)) if cut && Instant::now() >= until => Err(Error::OutOfTime),
            answered => answered,
        }
    }
}

/// What `player.inspect` tells of a character's saves after a clock advance: `true` when every save sent is answered,
/// or no shard holds the character (it left: nothing of it to wait for); `false` while one is pending, or while the
/// shard is too busy to answer (asked again within the wait).
///
/// # Errors
/// Any other failure: a shard gone, a malformed answer, the run's time limit.
pub fn saves_answered(inspected: Result<Value, Error>) -> Result<bool, Error> {
    match inspected {
        Ok(inspected) => {
            let save = &inspected["save"];
            match save["sent"].as_u64().zip(save["answered"].as_u64()) {
                Some((sent, answered)) => Ok(answered >= sent),
                None => Err(Error::NotJson("player.inspect".into())),
            }
        }
        Err(Error::Command { message, .. }) if is_no_player(&message) => Ok(true),
        Err(Error::Command { message, .. }) if is_busy(&message) => Ok(false),
        Err(error) => Err(error),
    }
}

/// Why [`block_on_until`] stopped a wait.
enum Stopped {
    /// Its end came.
    Elapsed,
    /// A signal stopped the run.
    Interrupted,
}

/// Runs `future` on `runtime` until it ends or `until` passes. `cancellable`: a script's wait, which a signal stops
/// ([`cancel`]): it looks at the flag at least every [`cancel::POLL`] (a slice that ends leaves the future where it
/// was, and the next goes on with it). A teardown's wait is not cancellable: it runs to its own end.
fn block_on_until<F: Future>(
    runtime: &Runtime,
    until: Instant,
    cancellable: bool,
    future: F,
) -> Result<F::Output, Stopped> {
    // The timers are made inside the runtime: a tokio timer needs its reactor when it is created.
    runtime.block_on(async {
        let mut future = std::pin::pin!(future);
        loop {
            if cancellable && cancel::requested() {
                return Err(Stopped::Interrupted);
            }
            let end = if cancellable { cancel::slice_end(until) } else { until };
            let left = end.saturating_duration_since(Instant::now());
            if let Ok(output) = tokio::time::timeout(left, future.as_mut()).await {
                return Ok(output);
            }
            if Instant::now() >= until {
                return Err(Stopped::Elapsed);
            }
        }
    })
}

/// A JSON object's map (empty for anything else).
fn object(value: Value) -> Map<String, Value> {
    match value {
        Value::Object(map) => map,
        _ => Map::new(),
    }
}

/// Runs a command over MCP; its JSON answer, or its error.
fn answer(mcp: &McpClient, name: &str, args: Map<String, Value>) -> Result<Value, Error> {
    let answer = mcp.call(name, args)?;
    if answer.is_error {
        return Err(Error::Command {
            name: name.to_owned(),
            message: answer.text,
        });
    }
    serde_json::from_str(&answer.text).map_err(|_| Error::NotJson(name.to_owned()))
}

/// One client's connection.
#[derive(Debug)]
struct LiveClient {
    connection: Option<ChannelClient>,
    account: u64,
    name: String,
    /// What a channel move needs: the session the login granted (its key, region, account name, channels).
    session: Arc<Granted>,
    /// Where the last `mz` the client received sends it, with the slot it names.
    moved: Option<(SocketAddr, u8)>,
    /// It followed that move: the lobby refuses the ticket again ([`Error::TicketUsed`]).
    followed: bool,
}

/// The channel the server list names at `addr`, the whole address `mz` gave (two channels may share a port on two
/// addresses): its IP address and its port.
#[must_use]
pub fn listed_channel(channels: &[client::ListedChannel], addr: SocketAddr) -> Option<u8> {
    channels
        .iter()
        .find(|listed| listed.port == addr.port() && listed.addr.parse::<IpAddr>().ok() == Some(addr.ip()))
        .map(|listed| listed.channel)
}

/// Where an `mz` line sends the client, and the slot it names.
fn move_target(line: &str) -> Option<(SocketAddr, u8)> {
    let moved = client::decode::<ChannelMove<'_>>(line).ok()?;
    let ip = moved.address.parse::<IpAddr>().ok()?;
    Some((SocketAddr::new(ip, moved.port), moved.slot.get()))
}

/// A script's world on a live server.
#[derive(Debug)]
pub struct LiveBackend {
    server: Arc<LiveServer>,
    runtime: Runtime,
    clients: Vec<LiveClient>,
    /// Every account the script used: their sessions must be gone when it ends.
    accounts: BTreeSet<u64>,
    /// The characters whose map joins the host marks ([`LiveBackend::mark_joins`]), by name without case: no longer
    /// when the script ends.
    marked: BTreeSet<String>,
    /// When the run must end: every wait of the script stops there ([`Backend::set_deadline`]).
    deadline: Option<Instant>,
    /// The script changed the content or the overlay (an MCP call or a client's `$` line): the end of the run brings
    /// the folder's content back.
    content_changed: bool,
}

impl LiveBackend {
    /// A script's world on `server`.
    ///
    /// # Errors
    /// The operating system's error when the client's runtime cannot start.
    pub fn new(server: Arc<LiveServer>) -> std::io::Result<Self> {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build()?;
        Ok(Self {
            server,
            runtime,
            clients: Vec::new(),
            accounts: BTreeSet::new(),
            marked: BTreeSet::new(),
            deadline: None,
            content_changed: false,
        })
    }

    fn client(&mut self, client: ClientId) -> Result<&mut LiveClient, Error> {
        self.clients
            .get_mut(client)
            .ok_or_else(|| Error::Usage(format!("no client {client}")))
    }

    /// When a wait of `wait` from now must end: then, or at the run's deadline; whether the deadline cut it.
    fn until(&self, wait: Duration) -> (Instant, bool) {
        let end = Instant::now() + wait;
        match self.deadline {
            Some(deadline) if deadline < end => (deadline, true),
            _ => (end, false),
        }
    }

    /// A command of the script: at most [`MCP_TIMEOUT`], cut at the run's deadline.
    fn call(&self, name: &str, args: Map<String, Value>) -> Result<Value, Error> {
        let (until, cut) = self.until(MCP_TIMEOUT);
        self.server.command(name, args, until, cut, true)
    }

    /// A content change, asked again while another one runs (at most [`CONTENT_BUSY_WAIT`], cut at `until`).
    /// `cancellable`: as [`LiveServer::command`].
    fn content_change(
        &self,
        name: &str,
        args: &Map<String, Value>,
        until: Instant,
        cut: bool,
        cancellable: bool,
    ) -> Result<Value, Error> {
        let busy_until = Instant::now() + CONTENT_BUSY_WAIT;
        loop {
            match self.server.command(name, args.clone(), until, cut, cancellable) {
                Err(Error::Command { message, .. })
                    if content_busy(&message) && Instant::now() < busy_until.min(until) =>
                {
                    if cancellable && cancel::requested() {
                        return Err(Error::Interrupted);
                    }
                    std::thread::sleep(POLL);
                }
                answered => return answered,
            }
        }
    }

    /// Brings the folder's content back: the overlay cleared and the staged plan dropped (a plan an earlier script
    /// staged is not the next one's to apply), then `content.apply` (`content.reset`). `cancellable`: a script's call;
    /// the end of a run's is not, and has its own time.
    fn reset_content(&self, cancellable: bool) -> Result<(), Error> {
        let (until, cut) = if cancellable {
            self.until(MCP_TIMEOUT)
        } else {
            (Instant::now() + MCP_TIMEOUT, false)
        };
        let clear = object(json!({ "clear": "yes", "drop_plan": "yes" }));
        self.server.command("content.overlay", clear, until, cut, cancellable)?;
        let answer = self.content_change("content.apply", &Map::new(), until, cut, cancellable)?;
        match answer["result"].as_str() {
            Some("applied" | "unchanged") => Ok(()),
            _ => Err(Error::Command {
                name: "content.apply".into(),
                message: format!("the folder's content was not brought back: {answer}"),
            }),
        }
    }

    /// Whether the world holds a session of `account` (in the world, or leaving until its final save is durable),
    /// asked by `until`; `None` when the host was too busy to answer (worth a retry). `cancellable`: as
    /// [`LiveServer::command`].
    fn has_session(&self, account: u64, until: Instant, cut: bool, cancellable: bool) -> Result<Option<bool>, Error> {
        let sessions = match self
            .server
            .command("sessions.list", Map::new(), until, cut, cancellable)
        {
            Ok(sessions) => sessions,
            Err(Error::Command { message, .. }) if is_busy(&message) => return Ok(None),
            Err(error) => return Err(error),
        };
        Ok(Some(sessions.as_array().is_some_and(|sessions| {
            sessions.iter().any(|s| s["account"] == json!(account))
        })))
    }

    /// Waits until the world holds no session of `account`, at most [`LEAVE_WAIT`] (and, for the script's own
    /// `leave`, until the run's deadline; the end of a run waits the whole time, so the next scenario starts clean).
    /// Every request of the wait ends by its deadline.
    fn wait_gone(&self, account: u64, name: &str, capped: bool) -> Result<(), Error> {
        let (deadline, cut) = if capped {
            self.until(LEAVE_WAIT)
        } else {
            (Instant::now() + LEAVE_WAIT, false)
        };
        loop {
            // The script's own `leave` is a script's wait (a signal stops it); the end of a run is the teardown.
            match self.has_session(account, deadline, cut, capped) {
                Ok(Some(false)) => return Ok(()),
                Ok(Some(true) | None) => {}
                // The wait's own end cut the request: as if the session were still there.
                Err(Error::Mcp(_)) if !cut && Instant::now() >= deadline => {}
                Err(error) => return Err(error),
            }
            if Instant::now() >= deadline {
                return Err(if cut {
                    Error::OutOfTime
                } else {
                    Error::StillThere(name.to_owned())
                });
            }
            if capped && cancel::requested() {
                return Err(Error::Interrupted);
            }
            std::thread::sleep(POLL);
        }
    }

    /// Waits until the saves of the script's characters in the world are answered (`player.inspect`: every save sent
    /// answered), at most [`SAVE_WAIT`] and the run's deadline: after a clock advance, the saves it caused are done
    /// when the script goes on, as in the simulator. A character no shard holds has nothing to wait for; a shard too
    /// busy to answer is asked again within the wait; any other failure (a shard gone) is the wait's error.
    fn wait_saves_answered(&self) -> Result<(), Error> {
        let (deadline, cut) = self.until(SAVE_WAIT);
        for live in self.clients.iter().filter(|live| live.connection.is_some()) {
            loop {
                let args = object(json!({ "player": live.name }));
                let answered = match self.server.command("player.inspect", args, deadline, cut, true) {
                    // The wait's own end cut the request: as if its saves were still pending.
                    Err(Error::Mcp(_)) if !cut && Instant::now() >= deadline => false,
                    inspected => saves_answered(inspected)?,
                };
                if answered {
                    break;
                }
                if Instant::now() >= deadline {
                    return Err(if cut {
                        Error::OutOfTime
                    } else {
                        Error::SavesPending(live.name.clone())
                    });
                }
                if cancel::requested() {
                    return Err(Error::Interrupted);
                }
                std::thread::sleep(POLL);
            }
        }
        Ok(())
    }

    /// Closes a connection, waiting at most until `until` for it to close (a connection that does not is dropped).
    fn close(&self, connection: ChannelClient, until: Instant) {
        let left = until.saturating_duration_since(Instant::now());
        let _ = self
            .runtime
            .block_on(async { tokio::time::timeout(left, connection.close()).await });
    }

    /// Reads the map join up to its first packet (`c_info`, which names the character: the world has it on its map
    /// then) and keeps the client.
    fn entered(&mut self, mut connection: ChannelClient, session: Arc<Granted>) -> Result<Entered, Error> {
        let (until, cut) = self.until(ENTRY_WAIT);
        let deadline = tokio::time::Instant::now() + until.saturating_duration_since(Instant::now());
        let mut received = Vec::new();
        let info = block_on_until(&self.runtime, until, true, async {
            loop {
                let left = deadline.saturating_duration_since(tokio::time::Instant::now());
                let line = connection.recv_within(left).await?;
                let is_info = header_of(&line) == "c_info";
                received.push(line);
                if is_info {
                    return Ok::<_, ClientError>(());
                }
            }
        });
        match info {
            Err(Stopped::Interrupted) => return Err(Error::Interrupted),
            Ok(Err(ClientError::TimedOut)) | Err(Stopped::Elapsed) if cut => return Err(Error::OutOfTime),
            Err(Stopped::Elapsed) => return Err(Error::Client(ClientError::TimedOut)),
            Ok(info) => info?,
        }
        let line = received.last().map_or("", String::as_str);
        let info = client::decode::<CharacterInfo<'_>>(line)?;
        let (character, name) = (info.character.get(), info.name.to_owned());
        let players = self.call("players.list", Map::new())?;
        let account = players
            .as_array()
            .and_then(|players| players.iter().find(|p| p["character"] == json!(character)))
            .and_then(|player| player["account"].as_u64())
            .ok_or_else(|| Error::NotJson("players.list".into()))?;
        self.accounts.insert(account);
        self.clients.push(LiveClient {
            connection: Some(connection),
            account,
            name: name.clone(),
            session,
            moved: None,
            followed: false,
        });
        Ok(Entered {
            client: self.clients.len() - 1,
            account,
            character,
            name,
            received,
        })
    }

    /// Has the host mark the end of each map join of the fixture's character in `slot` with [`super::JOIN_END`]
    /// (`packets.mark_joins`), from its entry on: the host writes it after the output of the step that joined the
    /// character, the place where the simulator puts it, so joins queued one after the other stay apart.
    fn mark_joins(&mut self, fixture: &Fixture, slot: u8) -> Result<(), Error> {
        let name = fixture
            .characters
            .iter()
            .find(|character| character.slot == slot)
            .map(|character| character.name.to_ascii_lowercase())
            .ok_or_else(|| Error::Usage(format!("{} has no character in slot {slot}", fixture.account)))?;
        // Kept for the teardown before the request: a request that reached the server but lost its answer is undone
        // too.
        if self.marked.insert(name.clone()) {
            self.call("packets.mark_joins", object(json!({ "player": name })))?;
        }
        Ok(())
    }

    /// Signs in with the fixture's account, enters `channel`, selects `slot` and sends `game_start`.
    fn sign_in(&self, fixture: &Fixture, slot: u8, channel: u8) -> Result<(ChannelClient, Granted), Error> {
        let password = fixture.password.as_deref().ok_or_else(|| {
            Error::Usage(format!(
                "fixture of {} has no password to sign in with",
                fixture.account
            ))
        })?;
        let line = client::password_login(&fixture.account, password, None);
        let (until, _) = self.until(ENTRY_WAIT);
        let sign_in = async {
            let granted = match client::login(self.server.login, &line).await? {
                LoginAnswer::Granted(granted) => granted,
                LoginAnswer::Refused(reason) => return Err(Error::LoginRefused(format!("{reason:?}"))),
                LoginAnswer::Nothing => return Err(Error::LoginRefused("no answer".into())),
            };
            let listed = granted
                .channels
                .iter()
                .find(|c| c.channel == channel)
                .ok_or_else(|| Error::Usage(format!("the server lists no channel {channel}")))?;
            let ip = listed.addr.parse::<IpAddr>().unwrap_or(self.server.login.ip());
            let addr = SocketAddr::new(ip, listed.port);
            let mut connection =
                ChannelClient::connect(addr, granted.key, &fixture.account, password, granted.region).await?;
            let list = connection.character_list().await?;
            let listed = list
                .iter()
                .any(|line| line.split(' ').nth(1) == Some(&slot.to_string()));
            if !listed {
                return Err(Error::Usage(format!(
                    "{} has no character in slot {slot}",
                    fixture.account
                )));
            }
            connection.enter_world(slot).await?;
            Ok((connection, granted))
        };
        match block_on_until(&self.runtime, until, true, sign_in) {
            Ok(signed_in) => signed_in,
            Err(Stopped::Interrupted) => Err(Error::Interrupted),
            Err(Stopped::Elapsed) => Err(if self.deadline.is_some_and(|deadline| deadline <= Instant::now()) {
                Error::OutOfTime
            } else {
                Error::LoginRefused(format!("no answer within {} s", ENTRY_WAIT.as_secs()))
            }),
        }
    }
}

impl Backend for LiveBackend {
    fn mode(&self) -> Mode {
        Mode::Live
    }

    fn set_deadline(&mut self, deadline: Instant) {
        self.deadline = Some(deadline);
    }

    /// The server is laid out already: a script's channels must be among its own, which the login checks. Its
    /// content is brought back to the folder's (the overlay cleared, then applied): a script starts from the content
    /// the simulator starts from, whatever an earlier one left.
    fn setup(&mut self, _: Setup) -> Result<(), Error> {
        if !self.clients.is_empty() {
            return Err(Error::Usage("setup comes before anything else".into()));
        }
        self.reset_content(true)
    }

    fn apply(&mut self, fixture: &Fixture) -> Result<Applied, Error> {
        let answer = self.call("fixture.apply", object(json!({ "fixture": fixture.to_json() })))?;
        let account = answer["account"]
            .as_u64()
            .ok_or_else(|| Error::NotJson("fixture.apply".into()))?;
        self.accounts.insert(account);
        Ok(Applied { account })
    }

    fn enter(&mut self, fixture: &Fixture, slot: u8, channel: u8) -> Result<Entered, Error> {
        self.mark_joins(fixture, slot)?;
        let (connection, granted) = self.sign_in(fixture, slot, channel)?;
        self.entered(connection, Arc::new(granted))
    }

    /// Waits for the client's connection to be closed after its `mz` (the world closes it), connects to the channel
    /// `mz` names, sends the session's key and `DAC <account> <slot> 0`, then `game_start` once it is answered `OK`
    /// (`docs/spec/connection/sessions.md` §3.1).
    fn follow(&mut self, client: ClientId) -> Result<(Entered, u8), Error> {
        let live = self.client(client)?;
        let Some((addr, slot)) = live.moved else {
            return Err(Error::NoMove(live.name.clone()));
        };
        let (followed, name) = (live.followed, live.name.clone());
        let session = Arc::clone(&live.session);
        let channel = listed_channel(&session.channels, addr).ok_or_else(|| {
            Error::Client(ClientError::Unexpected(format!(
                "mz names {addr}, which the server list does not"
            )))
        })?;
        let (until, cut) = self.until(ENTRY_WAIT);
        let dac = format!("DAC {} {slot} 0", session.account);
        let connect = async {
            let key: SessionKey = session.key;
            let mut connection =
                ChannelClient::connect_with_lines(addr, &key.get().to_string(), key, &[&dac], session.region).await?;
            let answer = connection.recv().await?;
            if answer != "OK" {
                return Err(ClientError::Unexpected(answer));
            }
            connection.send("game_start").await?;
            Ok(connection)
        };
        let connection = match block_on_until(&self.runtime, until, true, connect) {
            // The lobby ends a connection whose ticket was used (`docs/spec/connection/sessions.md` §3.1).
            Ok(Err(ClientError::Closed)) if followed => return Err(Error::TicketUsed(name)),
            Ok(connected) => connected?,
            Err(Stopped::Interrupted) => return Err(Error::Interrupted),
            Err(Stopped::Elapsed) if cut => return Err(Error::OutOfTime),
            Err(Stopped::Elapsed) => return Err(Error::Client(ClientError::TimedOut)),
        };
        let entered = self.entered(connection, session)?;
        self.client(client)?.followed = true;
        Ok((entered, channel))
    }

    /// Writes the line within [`SEND_WAIT`], cut at the run's deadline (a server that stops reading must not hold the
    /// run past its limit).
    fn send(&mut self, client: ClientId, line: &str) -> Result<(), Error> {
        // Marked before it is sent: a line written in part may still reach the server.
        if line_changes_content(line) {
            self.content_changed = true;
        }
        let (until, cut) = self.until(SEND_WAIT);
        let runtime = &self.runtime;
        let live = self
            .clients
            .get_mut(client)
            .ok_or_else(|| Error::Usage(format!("no client {client}")))?;
        let connection = live.connection.as_mut().ok_or_else(|| Error::Left(live.name.clone()))?;
        match block_on_until(runtime, until, true, connection.send(line)) {
            Ok(sent) => Ok(sent?),
            Err(Stopped::Interrupted) => Err(Error::Interrupted),
            Err(Stopped::Elapsed) if cut => Err(Error::OutOfTime),
            Err(Stopped::Elapsed) => Err(Error::Client(ClientError::TimedOut)),
        }
    }

    fn receive(&mut self, client: ClientId, deadline: Instant, into: &mut VecDeque<String>) -> Result<bool, Error> {
        let runtime = &self.runtime;
        let live = self
            .clients
            .get_mut(client)
            .ok_or_else(|| Error::Usage(format!("no client {client}")))?;
        let Some(connection) = live.connection.as_mut() else {
            return Ok(false);
        };
        let wait = deadline.saturating_duration_since(Instant::now());
        let came = match block_on_until(runtime, deadline, true, connection.recv_within(wait)) {
            Ok(came) => came,
            Err(Stopped::Elapsed) => Err(ClientError::TimedOut),
            Err(Stopped::Interrupted) => return Err(Error::Interrupted),
        };
        match came {
            Ok(line) => {
                let mut lines = vec![line];
                // What else already arrived, without waiting.
                while let Ok(line) = runtime.block_on(connection.recv_within(Duration::ZERO)) {
                    lines.push(line);
                }
                for line in lines {
                    if header_of(&line) == ChannelMove::HEADER {
                        live.moved = move_target(&line);
                    }
                    into.push_back(line);
                }
                Ok(true)
            }
            Err(ClientError::TimedOut) => Ok(false),
            Err(ClientError::Closed) => {
                live.connection = None;
                Ok(false)
            }
            Err(error) => Err(error.into()),
        }
    }

    fn is_closed(&self, client: ClientId) -> bool {
        self.clients.get(client).is_none_or(|live| live.connection.is_none())
    }

    fn leave(&mut self, client: ClientId) -> Result<(), Error> {
        let (until, _) = self.until(SEND_WAIT);
        let live = self.client(client)?;
        let (account, name) = (live.account, live.name.clone());
        if let Some(connection) = live.connection.take() {
            self.close(connection, until);
        }
        self.wait_gone(account, &name, true)
    }

    /// A content change is asked again while another one runs (on a dev server that watches its folder, the watcher
    /// may be reloading; the scratch server does not watch); one that changes the content or the overlay is undone
    /// when the script ends.
    fn command(&mut self, name: &str, args: Map<String, Value>) -> Result<Value, Error> {
        // MCP takes a command's name or tool name, not its aliases (`commands.md` §1): an alias the script uses
        // (`reload`, `tp`) is sent as the command's name, as the simulator resolves it.
        let name = super::command_name(name).unwrap_or(name);
        if changes_content(name) {
            self.content_changed = true;
        }
        if reloads(name) {
            let (until, cut) = self.until(MCP_TIMEOUT);
            self.content_change(name, &args, until, cut, true)
        } else {
            self.call(name, args)
        }
    }

    /// `time.advance` moves the frozen clock in one jump and answers once every shard ran what became due; the saves
    /// that sent are then waited for, so the script goes on after them, as in the simulator.
    fn advance(&mut self, ms: u64) -> Result<u64, Error> {
        let answer = self.call("time.advance", object(json!({ "ms": ms })))?;
        let now = answer["now_ms"]
            .as_u64()
            .ok_or_else(|| Error::NotJson("time.advance".into()))?;
        if ms > 0 {
            self.wait_saves_answered()?;
        }
        Ok(now)
    }

    fn now(&mut self) -> Result<u64, Error> {
        self.advance(0)
    }

    fn finish(&mut self) -> Result<Option<String>, Error> {
        let connections: Vec<ChannelClient> = self
            .clients
            .iter_mut()
            .filter_map(|live| live.connection.take())
            .collect();
        for connection in connections {
            self.close(connection, Instant::now() + SEND_WAIT);
        }
        // The teardown runs whole, even after the run's deadline or a signal: its requests get their own time and are
        // not cut by the first signal, and a failed step does not skip the next (the first error is reported).
        let mut failed = None;
        for &account in &self.accounts {
            if let Err(error) = self.wait_gone(account, &format!("account {account}"), false) {
                failed.get_or_insert(error);
            }
        }
        for name in core::mem::take(&mut self.marked) {
            let args = object(json!({ "player": name, "state": "off" }));
            let until = Instant::now() + MCP_TIMEOUT;
            if let Err(error) = self.server.command("packets.mark_joins", args, until, false, false) {
                failed.get_or_insert(error);
            }
        }
        if core::mem::take(&mut self.content_changed)
            && let Err(error) = self.reset_content(false)
        {
            failed.get_or_insert(error);
        }
        failed.map_or(Ok(None), Err)
    }
}

#[cfg(test)]
mod tests {
    use super::line_changes_content;

    /// The review of PR #10: a content change from a client's `$` line is undone at the end of the run too.
    #[test]
    fn a_dollar_line_that_changes_the_content_is_found() {
        for line in [
            "$reload",
            "$reload plan=3",
            "$content.rollback version=1",
            "$content.apply^plan=2",
            "$content.overlay clear=yes",
            "$content.plan",
        ] {
            assert!(line_changes_content(line), "{line}");
        }
        for line in [
            "$content.status",
            "$content.check",
            "$tp 1 2 3",
            "reload",
            "say $reload",
            "$",
        ] {
            assert!(!line_changes_content(line), "{line}");
        }
    }
}
