//! A scratch dev server for the live rung: the `server` binary in development mode on a throwaway PostgreSQL
//! database, the synthetic content, free loopback ports, MCP with a fresh token, a manual clock and login rates that
//! let one address sign in many times in a row (every scenario signs in from 127.0.0.1); stopped as an
//! operator stops it (SIGTERM), its database dropped afterwards. The binary's own live test starts one the same way
//! (`crates/server/tests/cases/live.rs`).

use control::http::Token;
use persistence::scratch::{ScratchDatabase, admin_url};
use std::collections::VecDeque;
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

/// A running scratch server.
#[derive(Debug)]
pub struct ScratchServer {
    child: Child,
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
            child,
            database: Some(database),
            runtime,
            dir,
            log,
            login,
            mcp,
            token,
        };
        if let Err(error) = server.wait_listening() {
            server.stop();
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
        let mut child = Command::new(binary)
            .args(["run", "--config"])
            .arg(&config)
            .env(TOKEN_VAR, token.expose())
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
                if let Ok(Some(status)) = self.child.try_wait() {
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
    /// folder. Whether it stopped cleanly.
    pub fn stop(mut self) -> bool {
        let pid = self.child.id().to_string();
        let asked = Command::new("kill")
            .args(["-TERM", &pid])
            .status()
            .is_ok_and(|status| status.success());
        let deadline = Instant::now() + STOP_WAIT;
        let mut clean = false;
        while asked && Instant::now() < deadline {
            match self.child.try_wait() {
                Ok(Some(status)) => {
                    clean = status.success();
                    break;
                }
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => break,
            }
        }
        if self.child.try_wait().ok().flatten().is_none() {
            let _ = self.child.kill();
            let _ = self.child.wait();
        }
        if let Some(database) = self.database.take() {
            clean &= self.runtime.block_on(database.drop_database()).is_ok();
        }
        let _ = std::fs::remove_dir_all(&self.dir);
        clean
    }
}
