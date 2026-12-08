//! [`Control`]: one call of a command, whatever the front end: find it, check who may run it in this mode, turn the
//! arguments into the keyed form, run it on the shards or the host, and join the answers.

use crate::args::{ArgError, from_json, from_line, usage};
use crate::chat;
use crate::command::{Caller, Command, Commands, HostCall, Mode, PlayerCaller, Run};
use crate::dispatch::{Dispatch, DispatchError, JoinError, join};
use crate::help;
use game_api::CommandError;
use serde_json::{Map, Value};
use std::fmt;
use std::sync::Arc;

/// Why a call did not run, or failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CallError {
    /// No command has this name.
    Unknown,
    /// The caller may not run it (its role, in game).
    Forbidden,
    /// The arguments do not fit (the reason, and the command's usage).
    Args(ArgError, String),
    /// The command answered an error.
    Command(CommandError),
    /// A shard did not answer.
    Unavailable(DispatchError),
    /// A shard answered something that is not a list for a command that gathers lists (a bug).
    Malformed,
}

impl fmt::Display for CallError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Unknown => f.write_str("no such command"),
            Self::Forbidden => f.write_str("not allowed"),
            Self::Args(error, usage) => write!(f, "{error}; usage: {usage}"),
            Self::Command(error) => fmt::Display::fmt(error, f),
            Self::Unavailable(error) => write!(f, "{error}; try again"),
            Self::Malformed => f.write_str("a shard answered a malformed list"),
        }
    }
}

impl std::error::Error for CallError {}

impl From<JoinError> for CallError {
    fn from(error: JoinError) -> Self {
        match error {
            JoinError::Command(error) => Self::Command(error),
            JoinError::Dispatch(error) => Self::Unavailable(error),
            JoinError::NotAList => Self::Malformed,
        }
    }
}

/// What a `$` line produced for the player: its chat lines, rendered and cut by `control` ([`chat`]); the world
/// writes each in a `say` (`runtime::answer_packets`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum GameAnswer {
    /// Nothing: the player may not run the command (the reference server's command handler answers a failed role
    /// check with nothing, so a player does not learn which commands exist).
    Silent,
    /// The answer, in its command's chat form (green in the chat).
    Done(Vec<String>),
    /// Why it failed (red in the chat).
    Failed(Vec<String>),
}

impl GameAnswer {
    /// A failure whose text is cut into chat lines ([`chat::error`]).
    #[must_use]
    pub fn failed(text: &str) -> Self {
        Self::Failed(chat::error(text))
    }
}

/// The command front ends' shared core: the commands, the way to the shards, the mode.
pub struct Control {
    commands: Commands,
    dispatch: Arc<dyn Dispatch>,
}

impl fmt::Debug for Control {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Control")
            .field("commands", &self.commands)
            .finish_non_exhaustive()
    }
}

impl Control {
    /// The front ends' core over `commands`, reaching the shards through `dispatch`.
    #[must_use]
    pub fn new(commands: Commands, dispatch: Arc<dyn Dispatch>) -> Self {
        Self { commands, dispatch }
    }

    /// The commands.
    #[must_use]
    pub const fn commands(&self) -> &Commands {
        &self.commands
    }

    /// The mode.
    #[must_use]
    pub const fn mode(&self) -> Mode {
        self.commands.mode()
    }

    /// Runs the command `tool` (its MCP tool name or its name) for the operator with the arguments of a JSON object.
    ///
    /// # Errors
    /// [`CallError`].
    pub async fn call_json(&self, tool: &str, arguments: &Map<String, Value>) -> Result<String, CallError> {
        let command = self.commands.by_tool(tool).ok_or(CallError::Unknown)?;
        let args = from_json(command.params, arguments)
            .map_err(|e| CallError::Args(e, usage(command.name, command.params)))?;
        self.run(command, Caller::Operator, args).await
    }

    /// Runs a `$` line of a player: `$<name> <words>` (`packets::chat::CommandLine`'s text), the name without regard
    /// to case (decision D173). A player below the command's role gets nothing (as the reference server's command
    /// handler); the errors read as decision D180 writes them, red, `<typed>` being the name as the player typed it:
    ///
    /// - an unknown command (a development command in production included): `Unknown command $<typed>. $help lists
    ///   yours.`;
    /// - arguments that do not fit: `<typed>: <reason>`, then `Usage: $<typed> <parameters>`;
    /// - the command's error: `<typed>: <message>` (a handler's usage error: `<typed>: wrong arguments`, then its
    ///   usage with `$<typed>`);
    /// - a shard busy or gone: `<typed>: busy, try again`.
    pub async fn game_line(&self, caller: PlayerCaller, line: &str) -> GameAnswer {
        let line = line.strip_prefix('$').unwrap_or(line);
        let (typed, words) = line.split_once([' ', '^']).unwrap_or((line, ""));
        let Some(command) = self.commands.get(typed) else {
            return GameAnswer::failed(&format!("Unknown command ${typed}. $help lists yours."));
        };
        if caller.role < command.access.role {
            return GameAnswer::Silent;
        }
        let args = match from_line(command.params, words, Some(&caller.name)) {
            Ok(args) => args,
            Err(error) => {
                return GameAnswer::failed(&format!(
                    "{typed}: {error}\nUsage: ${} {}",
                    typed.to_ascii_lowercase(),
                    help::params_usage(command.params)
                ));
            }
        };
        if matches!(command.run, Run::Help) {
            let args = game_api::Args::new(&args);
            let page = args.number::<usize>("page").unwrap_or(Some(1));
            return match help::chat(&self.commands, caller.role, typed, args.get("topic"), page) {
                Ok(lines) => GameAnswer::Done(lines),
                Err(lines) => GameAnswer::Failed(lines),
            };
        }
        match self.run(command, Caller::Player(caller), args).await {
            Ok(answer) => GameAnswer::Done(chat::render(command, &answer)),
            Err(error) => GameAnswer::failed(&game_error(command, typed, &error)),
        }
    }

    async fn run(&self, command: &Command, caller: Caller, args: String) -> Result<String, CallError> {
        // Not the arguments: a fixture carries a password.
        tracing::info!(command = command.name, caller = %CallerName(&caller), "command");
        match &command.run {
            Run::Host(handler) => handler(HostCall { caller, args }).await.map_err(CallError::Command),
            Run::Shard(reach) => {
                let answers = self.dispatch.every_shard(command.name, &args, &caller).await;
                join(*reach, answers).map_err(CallError::from)
            }
            Run::Help => {
                let args = game_api::Args::new(&args);
                let page = args.number::<usize>("page").unwrap_or(Some(1));
                help::listing(&self.commands, args.get("topic"), page).map_err(CallError::Command)
            }
        }
    }
}

/// The red text of a command's error in the chat (D180): `<typed>: <message>`; a handler's usage error as `<typed>:
/// wrong arguments` and its usage with `$<typed>` for the command's name.
fn game_error(command: &Command, typed: &str, error: &CallError) -> String {
    let typed_lower = typed.to_ascii_lowercase();
    match error {
        CallError::Command(CommandError::Usage(usage)) => {
            let rest = usage.strip_prefix(command.name).map_or(*usage, str::trim_start);
            format!("{typed}: wrong arguments\nUsage: ${typed_lower} {rest}")
        }
        CallError::Unavailable(_) => format!("{typed}: busy, try again"),
        error => format!("{typed}: {error}"),
    }
}

/// Who called, for the log.
struct CallerName<'a>(&'a Caller);

impl fmt::Display for CallerName<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Caller::Operator => f.write_str("operator"),
            Caller::Player(player) => write!(f, "{} ({})", player.name, player.session),
        }
    }
}
