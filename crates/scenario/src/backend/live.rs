//! [`LiveBackend`]: a script's world on a running dev server: the headless client over TCP, the world's commands, the
//! clock and the fixtures through MCP (`docs/spec/toolkit/scenarios.md` §3).

use super::{Applied, Backend, ClientId, Entered, Mode, Setup};
use crate::error::Error;
use crate::fixture::Fixture;
use crate::shapes::header_of;
use control::client::McpClient;
use control::http::Token;
use packets::world::character::CharacterInfo;
use serde_json::{Map, Value, json};
use std::collections::{BTreeSet, VecDeque};
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use std::time::{Duration, Instant};
use testkit::client::{self, ChannelClient, ClientError, LoginAnswer};
use tokio::runtime::Runtime;

/// How long a client waits for the world to put it on its map after `game_start`.
const ENTRY_WAIT: Duration = Duration::from_secs(10);
/// How long a client that leaves waits for the world to let its session go (final save included).
const LEAVE_WAIT: Duration = Duration::from_secs(15);
/// How often the world's sessions are looked at while waiting.
const POLL: Duration = Duration::from_millis(20);
/// How long an MCP call may take: the longest `wait.*` wait and some, as `server control`.
const MCP_TIMEOUT: Duration = Duration::from_secs(75);

/// A running dev server, shared by the scenarios of one run: its login address and its MCP endpoint. The world's
/// clock is frozen while they run, so time moves only when a script says (`time.advance`), as in the simulator.
#[derive(Debug)]
pub struct LiveServer {
    login: SocketAddr,
    mcp: McpClient,
    /// Whether the clock ran before the run froze it (it runs again at [`LiveServer::release`]).
    thaw: bool,
}

impl LiveServer {
    /// Connects to the server whose login listens on `login` and MCP on `mcp` (with `token`), and freezes its clock.
    ///
    /// # Errors
    /// [`Error`] when MCP does not answer or the clock cannot be frozen (a production server: `time.*` and
    /// `fixture.apply` exist in development mode only, decision D32).
    pub fn connect(login: SocketAddr, mcp: SocketAddr, token: Token) -> Result<Self, Error> {
        let mcp = McpClient::new(mcp, token, MCP_TIMEOUT);
        // Advancing by nothing works on a frozen clock and is refused on a running one: it tells which this is.
        let running = mcp.call("time.advance", object(json!({ "ms": 0 })))?.is_error;
        if running {
            answer(&mcp, "time.freeze", object(json!({ "state": "on" })))?;
        }
        Ok(Self {
            login,
            mcp,
            thaw: running,
        })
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

    fn command(&self, name: &str, args: Map<String, Value>) -> Result<Value, Error> {
        answer(&self.mcp, name, args)
    }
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
}

/// A script's world on a live server.
#[derive(Debug)]
pub struct LiveBackend {
    server: Arc<LiveServer>,
    runtime: Runtime,
    clients: Vec<LiveClient>,
    /// Every account the script used: their sessions must be gone when it ends.
    accounts: BTreeSet<u64>,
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
        })
    }

    fn client(&mut self, client: ClientId) -> Result<&mut LiveClient, Error> {
        self.clients
            .get_mut(client)
            .ok_or_else(|| Error::Usage(format!("no client {client}")))
    }

    /// Whether the world holds a session of `account` (in the world, or leaving until its final save is durable).
    fn has_session(&self, account: u64) -> Result<bool, Error> {
        let sessions = self.server.command("sessions.list", Map::new())?;
        Ok(sessions
            .as_array()
            .is_some_and(|sessions| sessions.iter().any(|s| s["account"] == json!(account))))
    }

    /// Waits until the world holds no session of `account`.
    fn wait_gone(&self, account: u64, name: &str) -> Result<(), Error> {
        let deadline = Instant::now() + LEAVE_WAIT;
        while self.has_session(account)? {
            if Instant::now() > deadline {
                return Err(Error::StillThere(name.to_owned()));
            }
            std::thread::sleep(POLL);
        }
        Ok(())
    }

    /// Signs in with the fixture's account, enters `channel`, selects `slot` and sends `game_start`.
    fn sign_in(&self, fixture: &Fixture, slot: u8, channel: u8) -> Result<ChannelClient, Error> {
        let password = fixture.password.as_deref().ok_or_else(|| {
            Error::Usage(format!(
                "fixture of {} has no password to sign in with",
                fixture.account
            ))
        })?;
        let line = client::password_login(&fixture.account, password, None);
        self.runtime.block_on(async {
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
            Ok(connection)
        })
    }
}

impl Backend for LiveBackend {
    fn mode(&self) -> Mode {
        Mode::Live
    }

    /// The server is laid out already: a script's channels must be among its own, which the login checks.
    fn setup(&mut self, _: Setup) -> Result<(), Error> {
        if self.clients.is_empty() {
            Ok(())
        } else {
            Err(Error::Usage("setup comes before anything else".into()))
        }
    }

    fn apply(&mut self, fixture: &Fixture) -> Result<Applied, Error> {
        let answer = self
            .server
            .command("fixture.apply", object(json!({ "fixture": fixture.to_json() })))?;
        let account = answer["account"]
            .as_u64()
            .ok_or_else(|| Error::NotJson("fixture.apply".into()))?;
        self.accounts.insert(account);
        Ok(Applied { account })
    }

    fn enter(&mut self, fixture: &Fixture, slot: u8, channel: u8) -> Result<Entered, Error> {
        let mut connection = self.sign_in(fixture, slot, channel)?;
        // The map join's first packet names the character: the world has it on its map then.
        let deadline = tokio::time::Instant::now() + ENTRY_WAIT;
        let mut received = Vec::new();
        let info = self.runtime.block_on(async {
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
        info?;
        let line = received.last().map_or("", String::as_str);
        let info = client::decode::<CharacterInfo<'_>>(line)?;
        let (character, name) = (info.character.get(), info.name.to_owned());
        let players = self.server.command("players.list", Map::new())?;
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
        });
        Ok(Entered {
            client: self.clients.len() - 1,
            account,
            character,
            name,
            received,
        })
    }

    fn send(&mut self, client: ClientId, line: &str) -> Result<(), Error> {
        let runtime = &self.runtime;
        let live = self
            .clients
            .get_mut(client)
            .ok_or_else(|| Error::Usage(format!("no client {client}")))?;
        let connection = live.connection.as_mut().ok_or_else(|| Error::Left(live.name.clone()))?;
        Ok(runtime.block_on(connection.send(line))?)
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
        match runtime.block_on(connection.recv_within(wait)) {
            Ok(line) => {
                into.push_back(line);
                // What else already arrived, without waiting.
                while let Ok(line) = runtime.block_on(connection.recv_within(Duration::ZERO)) {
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
        let live = self.client(client)?;
        let (account, name) = (live.account, live.name.clone());
        if let Some(connection) = live.connection.take() {
            self.runtime.block_on(connection.close());
        }
        self.wait_gone(account, &name)
    }

    fn command(&mut self, name: &str, args: Map<String, Value>) -> Result<Value, Error> {
        self.server.command(name, args)
    }

    fn advance(&mut self, ms: u64) -> Result<u64, Error> {
        let answer = self.server.command("time.advance", object(json!({ "ms": ms })))?;
        answer["now_ms"]
            .as_u64()
            .ok_or_else(|| Error::NotJson("time.advance".into()))
    }

    fn now(&mut self) -> Result<u64, Error> {
        self.advance(0)
    }

    fn finish(&mut self) -> Result<Option<String>, Error> {
        for live in &mut self.clients {
            if let Some(connection) = live.connection.take() {
                self.runtime.block_on(connection.close());
            }
        }
        for &account in &self.accounts {
            self.wait_gone(account, &format!("account {account}"))?;
        }
        Ok(None)
    }
}
