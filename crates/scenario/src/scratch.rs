//! A scratch dev server for the live rung: the `server` binary in development mode on a throwaway PostgreSQL
//! database, the synthetic content, free loopback ports, MCP with a fresh token, a manual clock and login rates that
//! let one address sign in many times in a row (every scenario signs in from 127.0.0.1); stopped as an
//! operator stops it (SIGTERM), its database dropped afterwards. The binary's own live test starts one the same way
//! (`crates/server/tests/cases/live.rs`).
//!
//! The child gets no `NOSVIBE_*` variable from the runner's environment: the scratch values are set explicitly, so a
//! shell set up for a shared database (`NOSVIBE_DATABASE_URL`) cannot point the scratch server at it. Dropped without
//! [`ScratchServer::stop`] (a panic), it still kills the process and drops the database.

use control::http::Token;
use persistence::scratch::{ScratchDatabase, admin_url};
use std::collections::VecDeque;
use std::ffi::{OsStr, OsString};
use std::io::{BufRead, BufReader};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// How long the server may take to start listening.
const START_WAIT: Duration = Duration::from_secs(30);
/// How long it may take to stop after SIGTERM.
const STOP_WAIT: Duration = Duration::from_secs(30);
/// How many of its last log lines are kept, to show when it fails.
const LOG_KEEP: usize = 200;
/// The variable the server reads its MCP token from (`server::config::CONTROL_TOKEN_VAR`).
pub const TOKEN_VAR: &str = "NOSVIBE_CONTROL_TOKEN";
/// The variable that overrides the server's database URL (`server::config::DATABASE_URL_VAR`).
pub const DATABASE_URL_VAR: &str = "NOSVIBE_DATABASE_URL";
/// The prefix of every variable the server reads.
const SERVER_VARS: &str = "NOSVIBE_";

/// A running scratch server.
#[derive(Debug)]
pub struct ScratchServer {
    /// `None` once stopped.
    child: Option<Child>,
    database: Option<ScratchDatabase>,
    runtime: tokio::runtime::Runtime,
    dir: PathBuf,
    log: Arc<Mutex<VecDeque<String>>>,
    /// The login server's address.
    pub login: SocketAddr,
    /// The MCP endpoint's address.
    pub mcp: SocketAddr,
    /// MCP's token.
    pub token: Token,
}

/// A free loopback port (released at once: a small race with other processes, acceptable for a test server).
fn free_port() -> Result<u16, String> {
    let port = TcpListener::bind("127.0.0.1:0").and_then(|listener| listener.local_addr());
    port.map(|addr| addr.port()).map_err(|e| format!("a free port: {e}"))
}

/// The scratch database's URL: the administration URL with the database replaced.
fn database_url(name: &str) -> String {
    let admin = admin_url();
    let base = |url: &str| url.trim_end_matches(|c| c != '/').trim_end_matches('/').to_owned();
    match admin.split_once('?') {
        Some((url, query)) => format!("{}/{name}?{query}", base(url)),
        None => format!("{}/{name}", base(&admin)),
    }
}

/// A token nobody else knows: the process and the time, in hexadecimal, long enough for MCP's rule (32 or more).
fn fresh_token() -> Result<Token, String> {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_nanos());
    let text = format!("scenario-{:08x}-{nanos:032x}", std::process::id());
    Token::new(&text).map_err(|_| "the scratch token is refused".to_owned())
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ScratchServer {
    /// Starts `binary` (the `server` binary) with two channels on `content`, and waits until it listens.
    ///
    /// # Errors
    /// A message when the database, the ports, the configuration or the process cannot be made, or the server does
    /// not listen in time (its last log lines are in the message).
    pub fn start(binary: &Path, content: &Path) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|e| format!("a runtime for the database: {e}"))?;
        let database = runtime
            .block_on(ScratchDatabase::create())
            .map_err(|e| format!("the scratch database ({}): {e}", admin_url()))?;
        let dir = std::env::temp_dir().join(format!("nosvibe-scenario-{}", std::process::id()));
        let started = Self::spawn(binary, content, &dir, database.name());
        let (child, login, mcp, token, log) = match started {
            Ok(started) => started,
            Err(error) => {
                let _ = runtime.block_on(database.drop_database());
                let _ = std::fs::remove_dir_all(&dir);
                return Err(error);
            }
        };
        let mut server = Self {
            child: Some(child),
            database: Some(database),
            runtime,
            dir,
            log,
            login,
            mcp,
            token,
        };
        if let Err(error) = server.wait_listening() {
            let _ = server.stop();
            return Err(error);
        }
        Ok(server)
    }

    #[expect(clippy::type_complexity, reason = "the parts of a started server, once")]
    fn spawn(
        binary: &Path,
        content: &Path,
        dir: &Path,
        database: &str,
    ) -> Result<(Child, SocketAddr, SocketAddr, Token, Arc<Mutex<VecDeque<String>>>), String> {
        let (login, first, second, mcp) = (free_port()?, free_port()?, free_port()?, free_port()?);
        std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let config = dir.join("server.toml");
        let text = format!(
            "[server]\nname = \"Scenarios\"\nlog = \"info\"\nmode = \"development\"\n\
             [login]\nbind = \"127.0.0.1:{login}\"\n\
             [[channels]]\nid = 1\nbind = \"127.0.0.1:{first}\"\npublic_address = \"127.0.0.1\"\n\
             [[channels]]\nid = 2\nbind = \"127.0.0.1:{second}\"\npublic_address = \"127.0.0.1\"\n\
             [database]\nurl = \"{url}\"\n\
             [world]\ncontent = \"{content}\"\nseed = 1\nclock = \"manual\"\n\
             [control]\nmcp_bind = \"127.0.0.1:{mcp}\"\n\
             [limits]\nconnection_burst = 1000\nconnection_refill_ms = 1\n\
             login_attempt_burst = 1000\nlogin_attempt_refill_ms = 1\n",
            url = database_url(database),
            content = content.display(),
        );
        std::fs::write(&config, text).map_err(|e| format!("{}: {e}", config.display()))?;
        let token = fresh_token()?;
        let url = database_url(database);
        let mut child = server_command(binary, &config, &token, &url, std::env::vars_os().map(|(name, _)| name))
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|e| format!("starting {}: {e}", binary.display()))?;
        let log = Arc::new(Mutex::new(VecDeque::with_capacity(LOG_KEEP)));
        if let Some(stderr) = child.stderr.take() {
            let kept = Arc::clone(&log);
            std::thread::spawn(move || {
                for line in BufReader::new(stderr).lines().map_while(Result::ok) {
                    let mut kept = lock(&kept);
                    if kept.len() == LOG_KEEP {
                        kept.pop_front();
                    }
                    kept.push_back(line);
                }
            });
        }
        let loopback = |port| SocketAddr::from(([127, 0, 0, 1], port));
        Ok((child, loopback(login), loopback(mcp), token, log))
    }

    /// Waits until the login and MCP accept connections.
    fn wait_listening(&mut self) -> Result<(), String> {
        let deadline = Instant::now() + START_WAIT;
        for addr in [self.login, self.mcp] {
            while TcpStream::connect_timeout(&addr, Duration::from_millis(200)).is_err() {
                if let Some(Ok(Some(status))) = self.child.as_mut().map(Child::try_wait) {
                    return Err(format!("the server ended ({status}):\n{}", self.last_log()));
                }
                if Instant::now() > deadline {
                    return Err(format!("the server does not listen on {addr}:\n{}", self.last_log()));
                }
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        Ok(())
    }

    /// Its last log lines.
    #[must_use]
    pub fn last_log(&self) -> String {
        lock(&self.log).iter().cloned().collect::<Vec<_>>().join("\n")
    }

    /// Stops it as an operator does (SIGTERM; killed if it does not stop in time), drops its database and its
    /// folder.
    ///
    /// # Errors
    /// What did not end cleanly: the server did not stop on SIGTERM in time or exited with a failure, or its database
    /// was not dropped (the database is named, to drop by hand).
    pub fn stop(mut self) -> Result<(), String> {
        let mut problems = Vec::new();
        if let Some(mut child) = self.child.take() {
            let pid = child.id().to_string();
            let asked = Command::new("kill")
                .args(["-TERM", &pid])
                .status()
                .is_ok_and(|status| status.success());
            let deadline = Instant::now() + STOP_WAIT;
            let mut ended = None;
            while asked && Instant::now() < deadline {
                match child.try_wait() {
                    Ok(Some(status)) => {
                        ended = Some(status);
                        break;
                    }
                    Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                    Err(_) => break,
                }
            }
            match ended {
                Some(status) if status.success() => {}
                Some(status) => problems.push(format!("the scratch server exited with {status}")),
                None => {
                    let _ = child.kill();
                    let _ = child.wait();
                    problems.push(format!(
                        "the scratch server did not stop within {} s of SIGTERM and was killed",
                        STOP_WAIT.as_secs()
                    ));
                }
            }
        }
        if let Some(database) = self.database.take() {
            let name = database.name().to_owned();
            if let Err(error) = self.runtime.block_on(database.drop_database()) {
                problems.push(format!("the scratch database {name} was not dropped: {error}"));
            }
        }
        let _ = std::fs::remove_dir_all(&self.dir);
        if problems.is_empty() {
            Ok(())
        } else {
            Err(problems.join("; "))
        }
    }
}

impl Drop for ScratchServer {
    /// Best effort after a panic: the process killed, the database dropped, the folder removed. [`ScratchServer::stop`]
    /// took them already when it ran.
    fn drop(&mut self) {
        if let Some(mut child) = self.child.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Some(database) = self.database.take() {
            let _ = self.runtime.block_on(database.drop_database());
        }
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// The command that starts the scratch server: `binary run --config <config>` with every variable the server reads
/// (`NOSVIBE_*`) of `inherited` removed, then the scratch database's URL and MCP's token set, so nothing in the
/// runner's environment can point the server elsewhere.
pub fn server_command(
    binary: &Path,
    config: &Path,
    token: &Token,
    database_url: &str,
    inherited: impl Iterator<Item = OsString>,
) -> Command {
    let mut command = Command::new(binary);
    command.args(["run", "--config"]).arg(config);
    for name in inherited {
        if name.to_str().is_some_and(|name| name.starts_with(SERVER_VARS)) {
            command.env_remove(&name);
        }
    }
    command
        .env(OsStr::new(DATABASE_URL_VAR), database_url)
        .env(OsStr::new(TOKEN_VAR), token.expose());
    command
}
