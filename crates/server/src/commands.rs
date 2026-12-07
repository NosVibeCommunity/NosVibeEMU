//! The command line: `run`, and the operator's commands that need no running server.

use crate::admin::{self, ServerState};
use crate::config::Config;
use crate::logs::LogRing;
use lobby::{DEFAULT_CODE_LIFETIME, Lobby, Stopped, issue_launcher_code};
use persistence::{
    AccountStatus, ClientPasswordDigest, CredentialHasher, Database, DatabaseConfig, HasherConfig, LoginName,
    NewAccount, Role,
};
use std::fmt;
use std::io::IsTerminal;
use std::path::{Path, PathBuf};
use std::sync::Arc;

/// The configuration file read when `--config` is not given.
pub const DEFAULT_CONFIG: &str = "server.toml";

/// What the command line asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Command {
    /// Runs the server until Ctrl-C.
    Run {
        /// The configuration file.
        config: PathBuf,
    },
    /// Creates an account; the password is read from standard input (without echo on a terminal).
    CreateAccount {
        /// The configuration file (for the database).
        config: PathBuf,
        /// The login name.
        name: String,
        /// The role.
        role: Role,
    },
    /// Issues a launcher code for an account and prints it.
    IssueToken {
        /// The configuration file (for the database).
        config: PathBuf,
        /// The account's login name.
        name: String,
    },
    /// Runs a command on the running server through its MCP endpoint (`control.mcp_bind`), and prints the answer;
    /// without a command, lists the commands.
    Control {
        /// The configuration file (for the endpoint and the token).
        config: PathBuf,
        /// The command, by its name (`players.list`) or its tool name (`players_list`).
        command: Option<String>,
        /// Its arguments, a JSON object (`{}` when absent).
        arguments: Option<String>,
    },
    /// Prints the usage.
    Help,
}

/// The usage text.
pub const USAGE: &str = "\
usage:
  server [run] [--config <file>]                        run the server (default file: server.toml)
  server account create <name> [--role <role>] [--config <file>]
                                                        create an account; the password is read from stdin
                                                        (typed without echo on a terminal, or piped as one line)
                                                        roles: player (default), moderator, trial-gm, gm, admin
  server token issue <name> [--config <file>]           print a launcher code for the account (2 minutes)
  server control [<command> [<json>]] [--config <file>] run a command on the running server through MCP
                                                        (control.mcp_bind) and print its JSON answer; without a
                                                        command, list the commands
  server help | -h | --help                             print this text
options come before `--`; put `--` before a name that starts with `-`";

/// The command line is not understood.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UsageError(pub String);

impl fmt::Display for UsageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}\n{USAGE}", self.0)
    }
}

impl std::error::Error for UsageError {}

/// Reads the command line (without the program name).
///
/// Options (`--config`, `--role`, `-h`/`--help`) may come anywhere before `--`; every argument after `--` is a word,
/// so a name may start with `-`. `help` is a command only as the first word: `server account create help` creates
/// the account `help`.
///
/// # Errors
/// [`UsageError`] for anything not in [`USAGE`].
pub fn parse_args(args: impl IntoIterator<Item = String>) -> Result<Command, UsageError> {
    let mut config = PathBuf::from(DEFAULT_CONFIG);
    let mut role = Role::Player;
    let mut words = Vec::new();
    let mut options_ended = false;
    // Errors name arguments by position and count only, never by value: an argument may be a secret (a fixture's
    // password in `server control fixture.apply <json>`), and the error goes to standard error (council J5).
    let mut position = 0;
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        position += 1;
        if options_ended {
            words.push(arg);
            continue;
        }
        match arg.as_str() {
            "--" => options_ended = true,
            "--config" => {
                position += 1;
                config = args
                    .next()
                    .ok_or_else(|| UsageError("--config needs a file".into()))?
                    .into();
            }
            "--role" => {
                position += 1;
                let text = args.next().ok_or_else(|| UsageError("--role needs a role".into()))?;
                role = parse_role(&text).ok_or_else(|| {
                    UsageError(format!(
                        "argument {position}: --role takes player, moderator, trial-gm, gm or admin"
                    ))
                })?;
            }
            "-h" | "--help" => return Ok(Command::Help),
            flag if flag.starts_with('-') => {
                return Err(UsageError(format!(
                    "argument {position} is not an option (put `--` before a name that starts with `-`)"
                )));
            }
            _ => words.push(arg),
        }
    }
    let words: Vec<&str> = words.iter().map(String::as_str).collect();
    match words.as_slice() {
        [] | ["run"] => Ok(Command::Run { config }),
        ["help", ..] => Ok(Command::Help),
        ["account", "create", name] => Ok(Command::CreateAccount {
            config,
            name: (*name).to_owned(),
            role,
        }),
        ["token", "issue", name] => Ok(Command::IssueToken {
            config,
            name: (*name).to_owned(),
        }),
        ["control"] => Ok(Command::Control {
            config,
            command: None,
            arguments: None,
        }),
        ["control", command] => Ok(Command::Control {
            config,
            command: Some((*command).to_owned()),
            arguments: None,
        }),
        ["control", command, arguments] => Ok(Command::Control {
            config,
            command: Some((*command).to_owned()),
            arguments: Some((*arguments).to_owned()),
        }),
        other => Err(UsageError(wrong_words(other))),
    }
}

/// What is wrong with words no command takes, by count: the words themselves are never repeated (council J5).
fn wrong_words(words: &[&str]) -> String {
    let given = words.len();
    match words {
        ["account", "create", ..] => format!("`account create` takes one name ({given} words given)"),
        ["token", "issue", ..] => format!("`token issue` takes one name ({given} words given)"),
        ["control", ..] => format!("`control` takes a command and at most one JSON object ({given} words given)"),
        _ => format!("no such command ({given} words given)"),
    }
}

fn parse_role(text: &str) -> Option<Role> {
    Some(match text {
        "player" => Role::Player,
        "moderator" => Role::Moderator,
        "trial-gm" => Role::TrialGameMaster,
        "gm" => Role::GameMaster,
        "admin" => Role::Administrator,
        _ => return None,
    })
}

/// Why a command failed; printed for the operator.
#[derive(Debug)]
pub struct Failed(pub String);

impl fmt::Display for Failed {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for Failed {}

fn failed(what: &str) -> impl Fn(&dyn fmt::Display) -> Failed + '_ {
    move |error| Failed(format!("{what}: {error}"))
}

/// Reads and checks the configuration file.
///
/// # Errors
/// [`Failed`] when it cannot be read or is invalid.
pub fn load_config(path: &PathBuf) -> Result<Config, Failed> {
    let text = std::fs::read_to_string(path).map_err(|e| failed("reading the configuration")(&e))?;
    Config::parse(&text).map_err(|e| Failed(format!("{}: {e}", path.display())))
}

/// Connects to the database and applies the migrations not yet applied.
async fn database(config: &Config) -> Result<Database, Failed> {
    let mut options = DatabaseConfig::new(config.database_url());
    options.max_connections = config.database.max_connections;
    let database = Database::connect(&options)
        .await
        .map_err(|e| failed("connecting to the database")(&e))?;
    database
        .migrate()
        .await
        .map_err(|e| failed("applying the migrations")(&e))?;
    Ok(database)
}

fn hasher() -> Result<CredentialHasher, Failed> {
    CredentialHasher::new(HasherConfig::RECOMMENDED).map_err(|e| failed("password hasher")(&e))
}

/// Runs the server until Ctrl-C (or SIGTERM on Unix), then stops it gracefully. `config_dir` is the configuration
/// file's folder (a relative `world.content` is read from it). Returns the stop's deadline (its start plus the
/// shutdown time), which also bounds the runtime's teardown: work still on the blocking pool (a password hash) must not
/// keep the process alive past it.
///
/// # Errors
/// [`Failed`] when the content, the database or a port is not available.
pub async fn run(config: &Config, config_dir: &Path, logs: Arc<LogRing>) -> Result<std::time::Instant, Failed> {
    let content_path = config.content_path(config_dir);
    let content = Arc::new(load_content(content_path.clone()).await?);
    tracing::info!(path = %content_path.display(), version = %content.version(), "content loaded");
    // The token first: a server asked to serve MCP without one does not start.
    let token = match config.control.mcp_bind {
        Some(_) => Some(
            config
                .control_token()
                .map_err(|e| failed("the control token")(&e))?
                .ok_or_else(|| {
                    Failed(format!(
                        "control.mcp_bind is set but no token is: set control.token or {}",
                        crate::config::CONTROL_TOKEN_VAR
                    ))
                })?,
        ),
        None => None,
    };
    let registry = Arc::new(registry().map_err(|e| failed("registering the systems")(&e))?);
    let database = database(config).await?;
    tracing::info!(migration = Database::latest_migration(), "database ready");
    let repos = database.repositories();
    let mut world_config = config.runtime(fresh_seed());
    world_config.recordings = config.recordings_path(config_dir);
    world_config.content = config.content(config_dir);
    let world = runtime::Runtime::start(
        &world_config,
        content,
        Arc::clone(&registry),
        &repos,
        tokio::runtime::Handle::current(),
    )
    .await
    .map_err(|e| failed("starting the world")(&e))?;
    if world.clock_mode() == runtime::ClockMode::Manual {
        tracing::warn!("the world's clock is manual: time moves only when told to (development only)");
    }
    let mode = config.mode();
    if mode == control::Mode::Development {
        tracing::warn!("development mode: the development commands are on (fixtures, injected packets, the clock)");
    }
    let lobby_config = config.lobby();
    // Made before the lobby starts: a fixture holds its account out of the lobby from the first command on.
    let sessions = Arc::new(Lobby::sessions(&lobby_config));
    let state = ServerState {
        content: world.content(),
        repos: repos.clone(),
        hasher: hasher()?,
        logs,
        dispatch: world.dispatch(),
        world_sessions: world.sessions(),
        sessions: Arc::clone(&sessions),
    };
    let control = match admin::build_control(mode, &registry, &world, state) {
        Ok(control) => control,
        Err(error) => {
            world
                .shutdown(tokio::time::Instant::now() + config.shutdown_grace())
                .await;
            return Err(Failed(format!("registering the commands: {error}")));
        }
    };
    // Aborted on every way out (a start that fails included): it holds the commands, which hold the runtime.
    let game_lines = AbortOnDrop(tokio::spawn(control::game::serve_game_lines(
        Arc::clone(&control),
        world.game_commands(),
    )));
    let mcp = match (config.control.mcp_bind, token) {
        // `control::http::start` logs the address it listens on.
        (Some(bind), Some(token)) => match admin::start_mcp(control, bind, token, config.control.max_connections).await
        {
            Ok(mcp) => Some(mcp),
            Err(error) => {
                drop(game_lines);
                world
                    .shutdown(tokio::time::Instant::now() + config.shutdown_grace())
                    .await;
                return Err(failed("starting MCP")(&error));
            }
        },
        _ => None,
    };
    let lobby = match Lobby::start_with_sessions(lobby_config, repos, hasher()?, world.gate(), sessions).await {
        Ok(lobby) => lobby,
        Err(error) => {
            if let Some(mcp) = mcp {
                mcp.stop().await;
            }
            drop(game_lines);
            world
                .shutdown(tokio::time::Instant::now() + config.shutdown_grace())
                .await;
            return Err(failed("binding the ports")(&error));
        }
    };
    // Where a channel move sends the client (`mz`): each channel's public address and bound port.
    let lobby_config = config.lobby();
    world.publish_channels(
        lobby_config
            .channels
            .iter()
            .filter_map(|channel| Some((channel.id, lobby.channel_addr(channel.id)?))),
    );
    stop_signal().await;
    tracing::info!("stopping");
    // The operators' front end first: no command reaches a world that stops.
    if let Some(mcp) = mcp {
        mcp.stop().await;
    }
    let deadline = stop(config, lobby, world).await;
    drop(game_lines);
    if tokio::time::timeout_at(deadline, database.close()).await.is_err() {
        tracing::error!("the database pool did not close in time");
    }
    Ok(deadline.into_std())
}

/// A task aborted when it is dropped.
struct AbortOnDrop(tokio::task::JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

/// Stops the lobby, then the world, within the shutdown time (`docs/spec/connection/sessions.md` §7): three fifths
/// for the connections (the lobby cancels those still running after three quarters of it), one fifth for the world's
/// final saves, one fifth for the database pool (the caller). One deadline, taken now, bounds every step; returns the
/// end of the whole stop. A recording still running or being written gets its own wait after the world's fifth
/// (`runtime::RECORDING_BUDGET`, `docs/spec/toolkit/recorder.md` §5); the database then still gets its fifth.
async fn stop(config: &Config, lobby: lobby::RunningLobby, world: runtime::Runtime) -> tokio::time::Instant {
    let start = tokio::time::Instant::now();
    let grace = config.shutdown_grace();
    let fifth = grace / 5;
    match lobby.stop(fifth.saturating_mul(3)).await {
        Stopped::Drained => {}
        Stopped::Cancelled(n) => tracing::warn!(connections = n, "connections cancelled after the grace period"),
        Stopped::Stuck(n) => tracing::error!(connections = n, "connections did not end even when cancelled"),
    }
    let stopped = world.shutdown(start + fifth.saturating_mul(4)).await;
    if !stopped.saves_drained || stopped.shards_late > 0 || stopped.realm_writes_unfinished > 0 {
        tracing::error!(?stopped, "the world did not save everyone in time");
    }
    if stopped.recordings_unfinished > 0 {
        tracing::error!(
            recordings = stopped.recordings_unfinished,
            "recordings were lost: not written when the world stopped"
        );
    }
    stop_end(start, grace, tokio::time::Instant::now())
}

/// The end of a stop that started at `start` with the shutdown time `grace`, the world having stopped at `now`:
/// `start + grace`, or later when the world's recordings took longer than its fifth, so the database pool and the
/// runtime's teardown still get their fifth after it.
#[must_use]
pub fn stop_end(
    start: tokio::time::Instant,
    grace: std::time::Duration,
    now: tokio::time::Instant,
) -> tokio::time::Instant {
    (start + grace).max(now + grace / 5)
}

/// The registry of the server: every system (`game`), and the world's commands, whose state is the runtime's.
///
/// # Errors
/// [`game_api::RegistryErrors`] when two registrations clash (a bug).
pub fn registry() -> Result<game_api::Registry, game_api::RegistryErrors> {
    let mut builder = game::builder();
    builder.add(runtime::WORLD_COMMANDS, runtime::register_world_commands);
    builder.build()
}

/// Loads the content folder off the async threads (it reads and checks every file).
async fn load_content(path: PathBuf) -> Result<content::Content, Failed> {
    let shown = path.display().to_string();
    tokio::task::spawn_blocking(move || {
        let loaded = content::load(&path);
        telemetry::trim_heap();
        loaded
    })
    .await
    .map_err(|e| failed("loading the content")(&e))?
    .map_err(|e| Failed(format!("loading the content from {shown}: {e}")))
}

/// A seed for a world whose configuration sets none: from the clock, logged at the start so a run can be replayed.
fn fresh_seed() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |since| {
            u64::try_from(since.as_nanos() & u128::from(u64::MAX)).unwrap_or(0)
        })
}

/// Waits for Ctrl-C, or SIGTERM on Unix.
async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            let ctrl_c = std::pin::pin!(tokio::signal::ctrl_c());
            let terminate = std::pin::pin!(terminate.recv());
            // Whichever comes first.
            let mut both = (ctrl_c, terminate);
            std::future::poll_fn(|cx| {
                if both.0.as_mut().poll(cx).is_ready() || both.1.as_mut().poll(cx).is_ready() {
                    std::task::Poll::Ready(())
                } else {
                    std::task::Poll::Pending
                }
            })
            .await;
            return;
        }
    }
    if tokio::signal::ctrl_c().await.is_err() {
        // No signal handler: run until killed.
        std::future::pending::<()>().await;
    }
}

/// One line of standard input: on a terminal, without echo and with a prompt printed only once echo is off, so the
/// password does not show on the screen or stay in its scrollback, and a program that answers the prompt never sees it
/// echoed; piped, as it comes.
fn read_password() -> std::io::Result<String> {
    let stdin = std::io::stdin();
    if stdin.is_terminal() {
        return read_from_terminal(&stdin);
    }
    let mut line = String::new();
    stdin.read_line(&mut line)?;
    Ok(line)
}

#[cfg(unix)]
fn read_from_terminal(stdin: &std::io::Stdin) -> std::io::Result<String> {
    read_hidden_line(stdin, &mut stdin.lock(), &mut std::io::stderr(), PASSWORD_PROMPT)
}

#[cfg(not(unix))]
fn read_from_terminal(_: &std::io::Stdin) -> std::io::Result<String> {
    Err(std::io::Error::new(
        std::io::ErrorKind::Unsupported,
        "typing the password on a terminal needs Unix here; pipe it to standard input instead",
    ))
}

/// What `server account create` prints before reading the password from a terminal.
pub const PASSWORD_PROMPT: &str = "password: ";

/// The end-of-file key of a terminal in line mode.
#[cfg(unix)]
const CTRL_D: u8 = 0x04;

/// The longest line [`read_hidden_line`] reads: far above any password the handshake carries.
pub const MAX_HIDDEN_LINE: usize = 1024;

/// Reads one line typed on `terminal` (read through `input`, the same terminal) without echo: echo is turned off
/// first, then `prompt` is written to `out`, then the line is read; the terminal's settings are restored however this
/// ends, and a line end is written to `out` for the Enter that was not echoed. Returns the line with its line end.
///
/// The terminal is in line mode for the read, also when it was left in character mode, so the line comes whole and
/// keeps its line editing (backspace works). Its signal keys are turned off for the read, so Ctrl-C
/// cannot end the process with echo still off; Ctrl-C ends the line instead (it becomes an extra end-of-line
/// character) and the read fails with [`std::io::ErrorKind::Interrupted`].
///
/// # Errors
/// The terminal's error when its settings cannot be read or changed or reading fails;
/// [`std::io::ErrorKind::Interrupted`] on Ctrl-C; [`std::io::ErrorKind::UnexpectedEof`] when Ctrl-D ends the line
/// before a line end (after some input too: the line is refused, never completed by a second read);
/// [`std::io::ErrorKind::InvalidData`] for a line longer than [`MAX_HIDDEN_LINE`] (the rest of it is discarded from the
/// terminal's input) or not UTF-8.
#[cfg(unix)]
pub fn read_hidden_line<T: std::os::fd::AsFd>(
    terminal: T,
    input: &mut impl std::io::Read,
    out: &mut impl std::io::Write,
    prompt: &str,
) -> std::io::Result<String> {
    use rustix::termios::{
        InputModes, LocalModes, OptionalActions, QueueSelector, SpecialCodeIndex, tcflush, tcgetattr, tcsetattr,
    };
    use std::io::{Error, ErrorKind};

    /// Puts the saved settings back when dropped, also on an error or a panic.
    struct Restore<T: std::os::fd::AsFd> {
        terminal: T,
        saved: rustix::termios::Termios,
    }

    impl<T: std::os::fd::AsFd> Drop for Restore<T> {
        fn drop(&mut self) {
            let _ = tcsetattr(&self.terminal, OptionalActions::Now, &self.saved);
        }
    }

    let saved = tcgetattr(&terminal)?;
    let interrupt = saved.special_codes[SpecialCodeIndex::VINTR];
    let mut hidden = saved.clone();
    hidden
        .local_modes
        .remove(LocalModes::ECHO | LocalModes::ECHONL | LocalModes::ISIG);
    // Line mode, whatever mode a program left the terminal in: in character mode a read returns the first keys typed,
    // which would look like a line ended by Ctrl-D.
    hidden.local_modes.insert(LocalModes::ICANON);
    // Enter ends the line also on a terminal left raw (Enter sends a carriage return there): translated to `\n`.
    hidden.input_modes.insert(InputModes::ICRNL);
    hidden.input_modes.remove(InputModes::IGNCR | InputModes::INLCR);
    if !saved.local_modes.contains(LocalModes::ICANON) {
        // Some systems keep the character mode's minimum count in the end-of-file slot: give Ctrl-D back its meaning.
        hidden.special_codes[SpecialCodeIndex::VEOF] = CTRL_D;
    }
    hidden.special_codes[SpecialCodeIndex::VEOL] = interrupt;
    tcsetattr(&terminal, OptionalActions::Now, &hidden)?;
    let restore = Restore { terminal, saved };

    out.write_all(prompt.as_bytes())?;
    out.flush()?;
    // In line mode one read returns one record, whole when it fits the buffer: up to and with its line end or Ctrl-C,
    // or up to a Ctrl-D, which ends the record without a character of its own (on an empty record, the end of the
    // input). The buffer holds the longest line taken plus one byte, so a record without a line end that does not fill
    // it was ended by Ctrl-D: it is refused, and nothing is read again (a second read would wait with echo off).
    let mut line = vec![0; MAX_HIDDEN_LINE + 1];
    let n = loop {
        match input.read(&mut line) {
            // A signal arrived during the read (not Ctrl-C: its signal is off), nothing was read.
            Err(error) if error.kind() == ErrorKind::Interrupted => {}
            read => break read?,
        }
    };
    line.truncate(n);
    let ended = if n == 0 {
        None
    } else if line.len() > MAX_HIDDEN_LINE {
        // The rest of the record must not reach whatever reads the terminal next (a shell would run it).
        let _ = tcflush(&restore.terminal, QueueSelector::IFlush);
        Some(Err(Error::new(ErrorKind::InvalidData, "the line is too long")))
    } else if interrupt != 0 && line.contains(&interrupt) {
        Some(Err(Error::new(ErrorKind::Interrupted, "interrupted")))
    } else if line.ends_with(b"\n") {
        Some(Ok(()))
    } else {
        None
    };
    drop(restore);
    out.write_all(b"\n")?;
    out.flush()?;
    match ended {
        None => Err(Error::new(
            ErrorKind::UnexpectedEof,
            "no line end before the end of the input",
        )),
        Some(Err(error)) => Err(error),
        Some(Ok(())) => {
            String::from_utf8(line).map_err(|_| Error::new(ErrorKind::InvalidData, "the line is not UTF-8"))
        }
    }
}

/// Creates an account with the password read from standard input (one line): typed without echo when standard input
/// is a terminal, read as it comes when it is piped.
///
/// # Errors
/// [`Failed`] when the name or password is not valid, or the account cannot be stored.
pub async fn create_account(config: &Config, name: &str, role: Role) -> Result<(), Failed> {
    let login = LoginName::new(name).map_err(|e| failed("login name")(&e))?;
    let password = read_password().map_err(|e| failed("reading the password")(&e))?;
    let password = password.trim_end_matches(['\r', '\n']);
    if !lobby::rules::password_allowed(password) {
        return Err(Failed(format!(
            "the password must be 1 to {} printable ASCII characters without spaces or `^` (the channel handshake \
             carries it as one word)",
            lobby::rules::MAX_PASSWORD_LEN
        )));
    }
    let credential = hasher()?
        .hash(&ClientPasswordDigest::from_password(password))
        .await
        .map_err(|e| failed("hashing the password")(&e))?;
    let database = database(config).await?;
    let account = database
        .repositories()
        .accounts
        .create_account(NewAccount {
            login,
            credential,
            role,
            status: AccountStatus::Active,
        })
        .await
        .map_err(|e| failed("creating the account")(&e));
    database.close().await;
    let account = account?;
    println!("account {} created with id {}", account.login, account.id);
    Ok(())
}

/// Issues a launcher code for an account and prints it.
///
/// # Errors
/// [`Failed`] when the account does not exist or the code cannot be stored.
pub async fn issue_token(config: &Config, name: &str) -> Result<(), Failed> {
    let login = LoginName::new(name).map_err(|e| failed("login name")(&e))?;
    let database = database(config).await?;
    let repos = database.repositories();
    let issued = async {
        let account = repos
            .accounts
            .find_by_login(&login)
            .await
            .map_err(|e| failed("looking up the account")(&e))?
            .ok_or_else(|| Failed(format!("no account {login}")))?;
        issue_launcher_code(repos.accounts.as_ref(), account.id, DEFAULT_CODE_LIFETIME)
            .await
            .map_err(|e| failed("issuing the code")(&e))
    }
    .await;
    database.close().await;
    println!("{}", issued?);
    Ok(())
}

/// How long `server control` waits for an answer: the longest `wait.*` wait and some.
pub const CONTROL_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(75);

/// Runs `command` with `arguments` (a JSON object) on the running server through MCP and prints the answer; without a
/// command, prints the commands (`name: summary`). Blocking: it needs no async runtime.
///
/// # Errors
/// [`Failed`] when MCP is off in the configuration, the server cannot be reached, or the command fails (its answer
/// is the message).
pub fn control_command(config: &Config, command: Option<&str>, arguments: Option<&str>) -> Result<(), Failed> {
    let bind = config
        .control
        .mcp_bind
        .ok_or_else(|| Failed("MCP is off: set control.mcp_bind in the configuration".into()))?;
    let token = config
        .control_token()
        .map_err(|e| failed("the control token")(&e))?
        .ok_or_else(|| {
            Failed(format!(
                "no control token: set control.token or {}",
                crate::config::CONTROL_TOKEN_VAR
            ))
        })?;
    let client = control::client::McpClient::new(bind, token, CONTROL_TIMEOUT);
    let Some(command) = command else {
        let tools = client.tools().map_err(|e| failed("listing the commands")(&e))?;
        for tool in tools {
            let name = tool["title"].as_str().or_else(|| tool["name"].as_str()).unwrap_or("?");
            let summary = tool["description"].as_str().unwrap_or("");
            println!("{name}: {summary}");
        }
        return Ok(());
    };
    let arguments = match arguments {
        None => serde_json::Map::new(),
        Some(text) => match serde_json::from_str(text) {
            Ok(serde_json::Value::Object(arguments)) => arguments,
            _ => {
                return Err(Failed(
                    "the arguments must be one JSON object, as in '{\"player\": \"name\"}'".into(),
                ));
            }
        },
    };
    // A fixed prefix, never the word typed: run without the command's name, the command position holds the
    // arguments (a fixture with its password), and the error goes to standard error (council L2). The server's own
    // refusal of an unknown name does not repeat it either.
    let answer = client
        .call(command, arguments)
        .map_err(|e| failed("running the command")(&e))?;
    if answer.is_error {
        return Err(Failed(answer.text));
    }
    println!("{}", answer.text);
    Ok(())
}
