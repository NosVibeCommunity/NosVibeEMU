//! Starting the `server` binary from a test or a tool, isolated from the caller's environment.
//!
//! The server reads variables that override its configuration file (`NOSVIBE_DATABASE_URL` the database,
//! `NOSVIBE_CONTROL_TOKEN` MCP's token; `server::config`). A shell set up for a shared development database would
//! otherwise point a scratch server, its `account create`, or a measurement's 101 fixtures at that database. Every
//! place that starts the binary (the live tests, the budget measurements, the scenario runner's scratch server)
//! builds its command here: every inherited `NOSVIBE_*` variable is removed and the scratch database's URL is set
//! explicitly. *Council K1 (and H6 before it).*

use std::ffi::{OsStr, OsString};
use std::path::Path;
use std::process::Command;

/// The variable that overrides the server's database URL (`server::config::DATABASE_URL_VAR`).
pub const DATABASE_URL_VAR: &str = "NOSVIBE_DATABASE_URL";
/// The variable the server reads its MCP token from (`server::config::CONTROL_TOKEN_VAR`).
pub const CONTROL_TOKEN_VAR: &str = "NOSVIBE_CONTROL_TOKEN";
/// The prefix of every variable the server reads.
pub const SERVER_VARS: &str = "NOSVIBE_";

/// `binary` with none of this process's `NOSVIBE_*` variables and [`DATABASE_URL_VAR`] set to `database_url`. The
/// caller adds the arguments, and the token ([`CONTROL_TOKEN_VAR`]) when the server needs one.
#[must_use]
pub fn command(binary: impl AsRef<OsStr>, database_url: &str) -> Command {
    command_from(binary, database_url, std::env::vars_os().map(|(name, _)| name))
}

/// As [`command`], with the names of the inherited variables given (a test passes its own).
#[must_use]
pub fn command_from(
    binary: impl AsRef<OsStr>,
    database_url: &str,
    inherited: impl IntoIterator<Item = OsString>,
) -> Command {
    let mut command = Command::new(binary);
    for name in inherited {
        if name.to_str().is_some_and(|name| name.starts_with(SERVER_VARS)) {
            command.env_remove(&name);
        }
    }
    command.env(DATABASE_URL_VAR, database_url);
    command
}

/// The value `command` gives the child for `name`: `Some(Some(value))` set, `Some(None)` removed, `None` inherited as
/// is. For tests of the isolation.
#[must_use]
pub fn child_value(command: &Command, name: &str) -> Option<Option<String>> {
    command
        .get_envs()
        .find(|(key, _)| *key == OsStr::new(name))
        .map(|(_, value)| value.map(|value| value.to_string_lossy().into_owned()))
}

/// `binary run --config <config>`, isolated ([`command`]).
#[must_use]
pub fn run(binary: impl AsRef<OsStr>, config: &Path, database_url: &str) -> Command {
    let mut command = command(binary, database_url);
    command.args(["run", "--config"]).arg(config);
    command
}
