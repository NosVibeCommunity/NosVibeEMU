//! The command line: `run`, and the operator's commands that need no running server.

use crate::config::Config;
use crate::world::StubWorld;
use lobby::{DEFAULT_CODE_LIFETIME, Lobby, Stopped, issue_launcher_code};
use persistence::{
    AccountStatus, ClientPasswordDigest, CredentialHasher, Database, DatabaseConfig, HasherConfig, LoginName,
    NewAccount, Role,
};
use std::fmt;
use std::io::IsTerminal;
use std::path::PathBuf;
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
    let mut args = args.into_iter();
    while let Some(arg) = args.next() {
        if options_ended {
            words.push(arg);
            continue;
        }
        match arg.as_str() {
            "--" => options_ended = true,
            "--config" => {
                config = args
                    .next()
                    .ok_or_else(|| UsageError("--config needs a file".into()))?
                    .into()
            }
            "--role" => {
                let text = args.next().ok_or_else(|| UsageError("--role needs a role".into()))?;
                role = parse_role(&text).ok_or_else(|| UsageError(format!("unknown role {text}")))?;
            }
            "-h" | "--help" => return Ok(Command::Help),
            flag if flag.starts_with('-') => {
                return Err(UsageError(format!(
                    "unknown option {flag} (put `--` before a name that starts with `-`)"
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
        other => Err(UsageError(format!("unknown command `{}`", other.join(" ")))),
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

/// Runs the server until Ctrl-C (or SIGTERM on Unix), then stops it gracefully. Returns the stop's deadline (its start
/// plus the shutdown time), which also bounds the runtime's teardown: work still on the blocking pool (a password
/// hash) must not keep the process alive past it.
///
/// # Errors
/// [`Failed`] when the database or a port is not available.
pub async fn run(config: &Config) -> Result<std::time::Instant, Failed> {
    let database = database(config).await?;
    tracing::info!(migration = Database::latest_migration(), "database ready");
    let lobby = Lobby::start(
        config.lobby(),
        database.repositories(),
        hasher()?,
        Arc::new(StubWorld::default()),
    )
    .await
    .map_err(|e| failed("binding the ports")(&e))?;
    stop_signal().await;
    tracing::info!("stopping");
    // The whole stop fits the shutdown time: four fifths for the connections (cancelled when they overrun), the rest
    // for the database pool, which waits for its connections to come back, and for the runtime's teardown (`main`).
    let grace = config.shutdown_grace();
    let deadline = tokio::time::Instant::now() + grace;
    match lobby.stop(grace.saturating_mul(4) / 5).await {
        Stopped::Drained => {}
        Stopped::Cancelled(n) => tracing::warn!(connections = n, "connections cancelled after the grace period"),
        Stopped::Stuck(n) => tracing::error!(connections = n, "connections did not end even when cancelled"),
    }
    if tokio::time::timeout_at(deadline, database.close()).await.is_err() {
        tracing::error!("the database pool did not close in time");
    }
    Ok(deadline.into_std())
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

/// One line of standard input: on a terminal with a prompt and without echo, so the password does not stay on the
/// screen or in its scrollback; piped, as it comes.
fn read_password() -> std::io::Result<String> {
    if std::io::stdin().is_terminal() {
        return rpassword::prompt_password("password: ");
    }
    let mut line = String::new();
    std::io::stdin().read_line(&mut line)?;
    Ok(line)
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
