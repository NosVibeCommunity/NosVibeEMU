//! A scratch dev server for the live rung: the `server` binary in development mode on a throwaway PostgreSQL
//! database, the synthetic content (watched: `[content] watch`, its change log in the scratch folder), free loopback
//! ports, MCP with a fresh token, a manual clock and login rates that let one address sign in many times in a row
//! (every scenario signs in from 127.0.0.1); stopped as an operator stops it (SIGTERM), its database dropped
//! afterwards. The binary's own live test starts one the same way
//! (`crates/server/tests/cases/live.rs`).
//!
//! The child gets no `NOSVIBE_*` variable from the runner's environment (`testkit::server`, shared with every place
//! that starts the binary): the scratch values are set explicitly, so a shell set up for a shared database
//! (`NOSVIBE_DATABASE_URL`) cannot point the scratch server at it. Dropped without
//! [`ScratchServer::stop`] (a panic), it still kills the process and drops the database.

use control::http::Token;
use persistence::scratch::{ScratchDatabase, ScratchSlot, shown_admin_url};
use std::collections::VecDeque;
use std::ffi::OsString;
use std::io::{BufRead, BufReader};
use std::net::{SocketAddr, TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};

/// How long the server may take to start listening.
const START_WAIT: Duration = Duration::from_secs(30);
/// How long it may take to stop after SIGTERM.
const STOP_WAIT: Duration = Duration::from_secs(30);
/// How long dropping the database of a start cut short may take.
pub const DISCARD_WAIT: Duration = Duration::from_secs(30);
/// How many of its last log lines are kept, to show when it fails.
const LOG_KEEP: usize = 200;
pub use testkit::server::{CONTROL_TOKEN_VAR as TOKEN_VAR, DATABASE_URL_VAR};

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

/// A token nobody else can guess: 32 bytes of the operating system's random generator, in hexadecimal (64
/// characters, within MCP's rule of 32 to 256).
fn fresh_token() -> Result<Token, String> {
    let text = lobby::random::hex_token().map_err(|e| format!("the scratch token: {e}"))?;
    Token::new(&text).map_err(|_| "the scratch token is refused".to_owned())
}

/// Creates the folder `dir` (not its parents), readable only by this user (mode 0700 on Unix): it holds the server's
/// configuration, whose database URL may carry a password. A folder already there is refused (someone else may have
/// made it).
///
/// # Errors
/// The operating system's error.
pub fn create_private_dir(dir: &Path) -> std::io::Result<()> {
    let mut builder = std::fs::DirBuilder::new();
    #[cfg(unix)]
    std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
    builder.create(dir)
}

/// Writes `text` to the new file `path`, readable only by this user (mode 0600 on Unix, set when the file is created,
/// before anything is written). A file already there is refused.
///
/// # Errors
/// The operating system's error.
pub fn write_private(path: &Path, text: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    std::io::Write::write_all(&mut options.open(path)?, text.as_bytes())
}

/// `error`, with what its teardown could not do on a line of its own.
fn with_teardown(error: String, teardown: Result<(), String>) -> String {
    match teardown {
        Ok(()) => error,
        Err(problem) => format!("{error}\n(teardown: {problem})"),
    }
}

/// Drops the database of a start cut short if its creation was sent (within [`DISCARD_WAIT`]; not cut by a signal).
fn discard(runtime: &tokio::runtime::Runtime, slot: &ScratchSlot) -> Result<(), String> {
    let left = |why: String| format!("the scratch database {} may be left behind: {why}", slot.name());
    let discarded = runtime.block_on(async { tokio::time::timeout(DISCARD_WAIT, slot.discard()).await });
    match discarded {
        Ok(Ok(())) => Ok(()),
        Ok(Err(error)) => Err(left(error.to_string())),
        Err(_) => Err(left(format!("no drop within {} s", DISCARD_WAIT.as_secs()))),
    }
}

fn lock<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl ScratchServer {
    /// Starts `binary` (the `server` binary) with two channels on `content`, and waits until it listens.
    ///
    /// # Errors
    /// A message when the database, the ports, the configuration or the process cannot be made, or the server does
    /// not listen in time (its last log lines are in the message, and what its teardown could not do), or a signal
    /// stopped the run while it started ([`crate::cancel::INTERRUPTED`]).
    pub fn start(binary: &Path, content: &Path) -> Result<Self, String> {
        Self::start_in(&ScratchSlot::new(), binary, content)
    }

    /// As [`ScratchServer::start`], on the scratch database of `slot`. Every wait of the start ends when a signal
    /// stops the run (the database's creation and migrations too, looked at every [`crate::cancel::POLL`]); what the
    /// start made by then is undone as after a failed start, and that teardown is not cut by the signal: a database
    /// whose creation was sent is dropped (within [`DISCARD_WAIT`]), the process stopped, the folder removed.
    ///
    /// # Errors
    /// As [`ScratchServer::start`].
    pub fn start_in(slot: &ScratchSlot, binary: &Path, content: &Path) -> Result<Self, String> {
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .map_err(|e| format!("a runtime for the database: {e}"))?;
        let database = match crate::cancel::block_on_cancellable(&runtime, slot.create("")) {
            Some(Ok(database)) => database,
            failed => {
                let error = match failed {
                    Some(Err(e)) => format!("the scratch database ({}): {e}", shown_admin_url()),
                    _ => crate::cancel::INTERRUPTED.to_owned(),
                };
                return Err(with_teardown(error, discard(&runtime, slot)));
            }
        };
        // A random part in the name: nobody can make the folder first and so read what the runner writes there.
        let dir = lobby::random::hex_token()
            .map_err(|e| format!("a name for the scratch folder: {e}"))
            .map(|unique| {
                std::env::temp_dir().join(format!(
                    "nosvibe-scenario-{}-{}",
                    std::process::id(),
                    unique.get(..16).unwrap_or_default()
                ))
            });
        // A signal that came while the database was made: no process is started.
        let started = match dir {
            _ if crate::cancel::requested() => Err(crate::cancel::INTERRUPTED.to_owned()),
            Err(error) => Err(error),
            Ok(dir) => Self::spawn(binary, content, &dir, database.url()).map(|started| (started, dir)),
        };
        let ((child, login, mcp, token, log), dir) = match started {
            Ok(started) => started,
            Err(error) => {
                // `spawn` removes its folder when it fails after making it.
                let name = database.name().to_owned();
                let dropped = runtime
                    .block_on(database.drop_database())
                    .map_err(|e| format!("the scratch database {name} was not dropped: {e}"));
                return Err(with_teardown(error, dropped));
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
            // Stopped as after a run: what did not end cleanly (a database left behind) is said too.
            return Err(with_teardown(error, server.stop()));
        }
        Ok(server)
    }

    #[expect(clippy::type_complexity, reason = "the parts of a started server, once")]
    fn spawn(
        binary: &Path,
        content: &Path,
        dir: &Path,
        url: &str,
    ) -> Result<(Child, SocketAddr, SocketAddr, Token, Arc<Mutex<VecDeque<String>>>), String> {
        let (login, first, second, mcp) = (free_port()?, free_port()?, free_port()?, free_port()?);
        create_private_dir(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let spawned = Self::spawn_in(binary, content, dir, url, [login, first, second, mcp]);
        if spawned.is_err() {
            let _ = std::fs::remove_dir_all(dir);
        }
        spawned
    }

    /// [`ScratchServer::spawn`] once its folder is made.
    #[expect(clippy::type_complexity, reason = "the parts of a started server, once")]
    fn spawn_in(
        binary: &Path,
        content: &Path,
        dir: &Path,
        url: &str,
        [login, first, second, mcp]: [u16; 4],
    ) -> Result<(Child, SocketAddr, SocketAddr, Token, Arc<Mutex<VecDeque<String>>>), String> {
        let config = dir.join("server.toml");
        let text = format!(
            "[server]\nname = \"Scenarios\"\nlog = \"info\"\nmode = \"development\"\n\
             [login]\nbind = \"127.0.0.1:{login}\"\n\
             [[channels]]\nid = 1\nbind = \"127.0.0.1:{first}\"\npublic_address = \"127.0.0.1\"\n\
             [[channels]]\nid = 2\nbind = \"127.0.0.1:{second}\"\npublic_address = \"127.0.0.1\"\n\
             [database]\nurl = \"{url}\"\n\
             [world]\ncontent = \"{content}\"\nseed = 1\nclock = \"manual\"\n\
             [content]\nwatch = true\n\
             [control]\nmcp_bind = \"127.0.0.1:{mcp}\"\n\
             [limits]\nconnection_burst = 1000\nconnection_refill_ms = 1\n\
             login_attempt_burst = 1000\nlogin_attempt_refill_ms = 1\n",
            content = content.display(),
        );
        write_private(&config, &text).map_err(|e| format!("{}: {e}", config.display()))?;
        let token = fresh_token()?;
        let mut child = server_command(binary, &config, &token, url, std::env::vars_os().map(|(name, _)| name))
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
                // A signal while it starts: stopped like a server that failed to start.
                if crate::cancel::requested() {
                    return Err(crate::cancel::INTERRUPTED.to_owned());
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
/// runner's environment can point the server elsewhere (`testkit::server::command_from`).
pub fn server_command(
    binary: &Path,
    config: &Path,
    token: &Token,
    database_url: &str,
    inherited: impl Iterator<Item = OsString>,
) -> Command {
    let mut command = testkit::server::command_from(binary, database_url, inherited);
    command
        .args(["run", "--config"])
        .arg(config)
        .env(TOKEN_VAR, token.expose());
    command
}
