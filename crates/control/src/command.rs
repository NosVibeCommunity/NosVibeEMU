//! [`Commands`]: every command the front ends know, from two sources: the shard commands the systems registered
//! (`game_api::Registry`), which run on the shards, and the host commands that `runtime` and `server` register here,
//! which run on the network runtime with the state of their crate (sessions, the clock, the logs, the database).

use crate::args::check_params;
use game_api::{Access, ChatForm, CommandError, Param, Reach, Registry, is_command_name};
use ids::ChannelId;
use std::fmt;
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use world::{Role, SessionId};

/// How the server runs: what its commands may do (`server.mode`).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Mode {
    /// Development and agents: every command.
    Development,
    /// Production (the default): no development command exists; every other command runs on every front end
    /// (decision D32).
    #[default]
    Production,
}

/// Where a host command exists.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Availability {
    /// In every mode.
    Always,
    /// Only in [`Mode::Development`] (fixtures, the clock): in production it is not registered at all.
    Development,
}

/// A player who runs a command from the `$` line.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PlayerCaller {
    /// The player's session.
    pub session: SessionId,
    /// The channel it plays on: its shard runs the command for it, every other for the operator.
    pub channel: ChannelId,
    /// What its account may do.
    pub role: Role,
    /// Its character's name: the value of a player parameter it leaves out.
    pub name: Box<str>,
    /// The line's number on its shard, given by the world, which the command's run on the player's own shard
    /// carries: a channel move the line asks for waits for that line's answer (`docs/spec/world/channels.md` §1).
    pub line: u64,
}

/// Who runs a command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Caller {
    /// The operator or an agent (MCP, the CLI): the token was checked.
    Operator,
    /// A player in game.
    Player(PlayerCaller),
}

/// One call of a host command.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HostCall {
    /// Who runs it (the front end checked the role and the mode).
    pub caller: Caller,
    /// Its keyed arguments, checked against its parameters (`game_api::Args` reads them).
    pub args: String,
}

/// What a host command's handler returns: its answer (one JSON value as text) when it is done.
pub type HostFuture = Pin<Box<dyn Future<Output = Result<String, CommandError>> + Send>>;

/// A host command's handler: a function of the state of the crate that registers it.
pub type HostHandler = Arc<dyn Fn(HostCall) -> HostFuture + Send + Sync>;

/// A host command, as `runtime` or `server` registers it.
#[derive(Clone, Copy, Debug)]
pub struct HostSpec {
    /// Its name, dotted: lowercase letters, digits, `.` and `_` (`game_api::is_command_name`).
    pub name: &'static str,
    /// Shorter names for the `$` line.
    pub aliases: &'static [&'static str],
    /// One line on what it does.
    pub summary: &'static str,
    /// Its parameters.
    pub params: &'static [Param],
    /// Who may run it.
    pub access: Access,
    /// Where it exists.
    pub availability: Availability,
    /// How its answer reads in the chat of the `$` line (`game_api::ChatForm`); MCP and the CLI answer the JSON.
    pub chat: ChatForm,
}

impl HostSpec {
    /// The same command, its answer read in the chat as `chat`: what a command declares on a spec that a
    /// registration helper built with [`ChatForm::Generic`] (`runtime`'s `spec(..).with_chat(..)`).
    #[must_use]
    pub const fn with_chat(self, chat: ChatForm) -> Self {
        Self { chat, ..self }
    }
}

/// What runs a command.
#[derive(Clone)]
pub enum Run {
    /// A shard command: every shard runs it, the answers are joined by its reach.
    Shard(Reach),
    /// A host command.
    Host(HostHandler),
    /// `help`, built into `control` (decision D172): it reads the commands themselves ([`crate::help`]).
    Help,
}

impl fmt::Debug for Run {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Shard(reach) => f.debug_tuple("Shard").field(reach).finish(),
            Self::Host(_) => f.write_str("Host"),
            Self::Help => f.write_str("Help"),
        }
    }
}

/// One command, as the front ends see it.
#[derive(Clone, Debug)]
pub struct Command {
    /// Its name.
    pub name: &'static str,
    /// Its aliases.
    pub aliases: &'static [&'static str],
    /// The crate or system that registered it.
    pub owner: &'static str,
    /// One line on what it does.
    pub summary: &'static str,
    /// Its parameters.
    pub params: &'static [Param],
    /// Who may run it.
    pub access: Access,
    /// How its answer reads in the chat of the `$` line (`crate::chat` renders it).
    pub chat: ChatForm,
    /// What runs it.
    pub run: Run,
}

impl Command {
    /// Its MCP tool name: the name with `_` for every `.`, since some clients refuse dots in tool names (D23).
    #[must_use]
    pub fn tool_name(&self) -> String {
        tool_name(self.name)
    }
}

/// The MCP tool name of a command name.
#[must_use]
pub fn tool_name(name: &str) -> String {
    name.replace('.', "_")
}

/// A registration [`CommandsBuilder::build`] refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommandsError {
    /// A name, alias or tool name taken by another command, or malformed.
    BadName {
        /// The name.
        name: String,
        /// Who registered it.
        owner: &'static str,
    },
    /// Parameters that do not make one argument line (as `game_api` checks them).
    BadParams {
        /// The command.
        command: &'static str,
        /// The parameter.
        param: &'static str,
    },
}

impl fmt::Display for CommandsError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadName { name, owner } => write!(f, "`{owner}`: command name {name:?} is taken or malformed"),
            Self::BadParams { command, param } => {
                write!(
                    f,
                    "command `{command}`: parameter {param:?} is malformed, taken or out of order"
                )
            }
        }
    }
}

impl std::error::Error for CommandsError {}

/// Gathers the commands, then checks them into [`Commands`].
#[derive(Debug)]
pub struct CommandsBuilder {
    mode: Mode,
    commands: Vec<Command>,
    errors: Vec<CommandsError>,
}

impl CommandsBuilder {
    /// No command yet, for a server in `mode`.
    #[must_use]
    pub const fn new(mode: Mode) -> Self {
        Self {
            mode,
            commands: Vec::new(),
            errors: Vec::new(),
        }
    }

    /// Adds every command of the shards' registry (the registry checked their names and parameters), but the
    /// development-only ones in production.
    pub fn shard_commands(&mut self, registry: &Registry) -> &mut Self {
        for (system, spec) in registry.commands() {
            if self.mode == Mode::Production && registry.is_development(spec.name) {
                continue;
            }
            self.add(Command {
                name: spec.name,
                aliases: spec.aliases,
                owner: system,
                summary: spec.summary,
                params: spec.params,
                access: spec.access,
                chat: spec.chat,
                run: Run::Shard(spec.reach),
            });
        }
        self
    }

    /// Adds a host command of `owner` (`runtime`, `server`). A development command is left out in production.
    pub fn host(&mut self, owner: &'static str, spec: HostSpec, handler: HostHandler) -> &mut Self {
        if spec.availability == Availability::Development && self.mode == Mode::Production {
            return self;
        }
        if let Some(param) = check_params(spec.params) {
            self.errors.push(CommandsError::BadParams {
                command: spec.name,
                param,
            });
            return self;
        }
        self.add(Command {
            name: spec.name,
            aliases: spec.aliases,
            owner,
            summary: spec.summary,
            params: spec.params,
            access: spec.access,
            chat: spec.chat,
            run: Run::Host(handler),
        });
        self
    }

    fn add(&mut self, command: Command) {
        let tool = command.tool_name();
        let names = || core::iter::once(command.name).chain(command.aliases.iter().copied());
        for (index, name) in names().enumerate() {
            let taken = self
                .commands
                .iter()
                .any(|c| c.answers_to(name) || c.tool_name() == tool_name(name))
                || names().take(index).any(|earlier| earlier == name);
            if !is_command_name(name) || taken {
                self.errors.push(CommandsError::BadName {
                    name: name.to_owned(),
                    owner: command.owner,
                });
                return;
            }
        }
        if self.commands.iter().any(|c| c.tool_name() == tool) {
            self.errors.push(CommandsError::BadName {
                name: tool,
                owner: command.owner,
            });
            return;
        }
        self.commands.push(command);
    }

    /// The commands, sorted by name, with `help` (decision D172), or every registration refused.
    ///
    /// # Errors
    /// The [`CommandsError`]s, in the order made.
    pub fn build(mut self) -> Result<Commands, Vec<CommandsError>> {
        self.add(crate::help::command());
        if !self.errors.is_empty() {
            return Err(self.errors);
        }
        let mut commands = self.commands;
        commands.sort_by_key(|c| c.name);
        Ok(Commands {
            mode: self.mode,
            commands,
        })
    }
}

impl Command {
    /// Whether `name` is its name or one of its aliases, without regard to case (names are lowercase; decision D173:
    /// `$Speed` is `$speed`).
    fn answers_to(&self, name: &str) -> bool {
        self.name.eq_ignore_ascii_case(name) || self.aliases.iter().any(|alias| alias.eq_ignore_ascii_case(name))
    }
}

/// Every command of the server, by name.
#[derive(Debug)]
pub struct Commands {
    mode: Mode,
    commands: Vec<Command>,
}

impl Commands {
    /// The mode it was built for.
    #[must_use]
    pub const fn mode(&self) -> Mode {
        self.mode
    }

    /// Every command, by name.
    pub fn iter(&self) -> impl Iterator<Item = &Command> {
        self.commands.iter()
    }

    /// The command with this name or alias, without regard to case (decision D173).
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&Command> {
        self.commands.iter().find(|c| c.answers_to(name))
    }

    /// The command with this MCP tool name (or its dotted name).
    #[must_use]
    pub fn by_tool(&self, tool: &str) -> Option<&Command> {
        self.commands.iter().find(|c| c.name == tool || c.tool_name() == tool)
    }
}
