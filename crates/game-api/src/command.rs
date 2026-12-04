//! Commands: what an operator, an agent or a game master runs by name (plan §10.2.1). Systems register theirs; the
//! front ends (MCP, the CLI, the in-game `$` line) live in `control` (task 2.10).

use crate::ctx::Ctx;
use core::fmt;
use world::{PlayerKey, Role};

/// Who may run a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    /// The lowest role of a player who may run it in game.
    pub role: Role,
    /// Whether it changes the world (refused where only reading is allowed, such as MCP in production).
    pub changes_state: bool,
}

/// Who runs a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    /// A player in game (`$` line), checked against [`Access::role`].
    Player(PlayerKey),
    /// The server's operator or an agent, through MCP or the CLI (their front end checked the token and the mode).
    Operator,
}

/// One call of a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandCall<'a> {
    /// Who runs it.
    pub caller: Caller,
    /// Its arguments, as written after the command's name.
    pub args: &'a str,
}

/// Why a command did not run.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CommandError {
    /// No command has this name.
    Unknown,
    /// The caller may not run it.
    Forbidden,
    /// The arguments do not fit; the text is the command's usage.
    Usage(&'static str),
    /// Something it names does not exist (a player, a map).
    NotFound(&'static str),
    /// It cannot run now; the text says why.
    Refused(&'static str),
}

impl fmt::Display for CommandError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown => f.write_str("no such command"),
            Self::Forbidden => f.write_str("not allowed"),
            Self::Usage(usage) => write!(f, "usage: {usage}"),
            Self::NotFound(what) => write!(f, "{what} not found"),
            Self::Refused(why) => f.write_str(why),
        }
    }
}

impl std::error::Error for CommandError {}

/// What a command runs: its answer is text for the caller.
pub type CommandHandler = for<'s> fn(&mut Ctx<'s>, CommandCall<'_>) -> Result<String, CommandError>;

/// A command, as a system registers it.
#[derive(Clone, Copy, Debug)]
pub struct CommandSpec {
    /// Its name, dotted (`player.teleport`).
    pub name: &'static str,
    /// One line on what it does.
    pub summary: &'static str,
    /// Who may run it.
    pub access: Access,
    /// What runs.
    pub handler: CommandHandler,
}
