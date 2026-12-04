//! Commands: what an operator, an agent or a game master runs by name (plan §10.2.1). Systems register theirs; the
//! front ends (MCP, the CLI, the in-game `$` line) live in `control` (`docs/spec/toolkit/commands.md`).
//!
//! A command declares its parameters ([`Param`]); every front end turns what its caller wrote (a JSON object, a `$`
//! line) into one form, the **keyed arguments** a handler reads with [`Args`]: `name=value` words separated by one
//! space, in the order of the parameters (`map=1 x=4 y=3 player=Alice`); a [`ParamKind::Text`] or [`ParamKind::Json`]
//! argument, which takes the rest of the line, comes last after a line break (`player=Alice\nline=say hello`). No
//! other value holds a space, a line break or `=`. The front end has checked them against the parameters before the
//! handler runs.
//!
//! An answer is one JSON value as text. Where it runs is its [`Reach`].

use crate::ctx::Ctx;
use core::fmt;
use world::{PlayerKey, Role};

/// Who may run a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Access {
    /// The lowest role of a player who may run it in game.
    pub role: Role,
    /// Whether it changes the world: shown to MCP clients (`readOnlyHint`). It restricts no front end: production
    /// leaves out the development-only commands instead (decision D32, `docs/spec/toolkit/commands.md` §4).
    pub changes_state: bool,
}

/// Who runs a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Caller {
    /// A player in game (`$` line), on the shard that holds it, checked against [`Access::role`]. The other shards a
    /// command reaches run it for the [`Caller::Operator`]: the front end checked the role once.
    Player(PlayerKey),
    /// The server's operator or an agent, through MCP or the CLI (their front end checked the token and the mode).
    Operator,
}

/// One call of a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct CommandCall<'a> {
    /// Who runs it.
    pub caller: Caller,
    /// Its keyed arguments (see the module documentation); read them with [`Args`].
    pub args: &'a str,
}

impl<'a> CommandCall<'a> {
    /// Its arguments, to read.
    #[must_use]
    pub fn args(&self) -> Args<'a> {
        Args::new(self.args)
    }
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

/// What a command runs: its answer is one JSON value, as text.
pub type CommandHandler = for<'s> fn(&mut Ctx<'s>, CommandCall<'_>) -> Result<String, CommandError>;

/// What finishes a command's answer once the engine ran what its handler asked ([`Ctx::answer_when_settled`]): it gets
/// the handler's answer (what it needs to know, as text) and reads the world as the requests left it; its answer is
/// the command's.
pub type SettledAnswer = for<'s> fn(&Ctx<'s>, &str) -> Result<String, CommandError>;

/// Where a command runs. Every shard holds part of the world (its channels), so a command for the world runs on
/// each, and the front end joins the answers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Reach {
    /// Every shard runs it and answers a JSON array; the answers are joined in shard order. For lists, and for an
    /// action on everyone (a shout).
    Every,
    /// Every shard runs it; the shard that holds what it names (a player) answers, every other answers
    /// [`CommandError::NotFound`]. The handler looks for its target before it checks anything else, so the shards
    /// that do not hold it all answer the same.
    Find,
}

/// What a parameter takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ParamKind {
    /// A whole number (within `i64`).
    Integer,
    /// One word: no space, line break, `^` or `=`.
    Word,
    /// One of these words.
    Choice(&'static [&'static str]),
    /// A character's name. In game, left out, it is the caller's own.
    Player,
    /// Free text, the rest of the line (the last parameter only).
    Text,
    /// A JSON value, the rest of the line (the last parameter only).
    Json,
}

impl ParamKind {
    /// Whether the parameter takes the rest of the line (so it comes last).
    #[must_use]
    pub const fn is_rest(self) -> bool {
        matches!(self, Self::Text | Self::Json)
    }
}

/// One parameter of a command.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Param {
    /// Its name: lowercase letters, digits and `_`.
    pub name: &'static str,
    /// What it takes.
    pub kind: ParamKind,
    /// Whether it must be given (in game, a [`ParamKind::Player`] left out is the caller's own).
    pub required: bool,
    /// One line on what it is.
    pub summary: &'static str,
}

impl Param {
    /// A parameter that must be given.
    #[must_use]
    pub const fn required(name: &'static str, kind: ParamKind, summary: &'static str) -> Self {
        Self {
            name,
            kind,
            required: true,
            summary,
        }
    }

    /// A parameter that may be left out.
    #[must_use]
    pub const fn optional(name: &'static str, kind: ParamKind, summary: &'static str) -> Self {
        Self {
            name,
            kind,
            required: false,
            summary,
        }
    }
}

/// A command, as a system registers it.
#[derive(Clone, Copy, Debug)]
pub struct CommandSpec {
    /// Its name, dotted (`player.teleport`): lowercase letters, digits, `.` and `_`.
    pub name: &'static str,
    /// Shorter names a game master may type after `$` (`teleport`), of the same letters.
    pub aliases: &'static [&'static str],
    /// One line on what it does.
    pub summary: &'static str,
    /// Its parameters, in the order a `$` line writes them.
    pub params: &'static [Param],
    /// Who may run it.
    pub access: Access,
    /// Where it runs.
    pub reach: Reach,
    /// What runs.
    pub handler: CommandHandler,
}

/// Whether `name` is a well-formed command name or alias: non-empty, lowercase ASCII letters, digits, `.` and `_`,
/// starting with a letter.
#[must_use]
pub fn is_command_name(name: &str) -> bool {
    name.as_bytes().first().is_some_and(u8::is_ascii_lowercase)
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'_')
}

/// Keyed arguments (see the module documentation), as a handler reads them. Borrows the call's text; allocates
/// nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Args<'a> {
    /// The `name=value` words.
    words: &'a str,
    /// The argument that takes the rest of the line, as `name=value`, if any.
    rest: Option<&'a str>,
}

/// An argument that is missing or does not read as its parameter's kind: the parameter's name.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BadArg(pub &'static str);

impl<'a> Args<'a> {
    /// The arguments in `line`.
    #[must_use]
    pub fn new(line: &'a str) -> Self {
        match line.split_once('\n') {
            Some((words, rest)) => Self {
                words,
                rest: Some(rest),
            },
            None => Self {
                words: line,
                rest: None,
            },
        }
    }

    /// The value of `name`, if given.
    #[must_use]
    pub fn get(&self, name: &str) -> Option<&'a str> {
        let keyed = |item: &'a str| {
            item.split_once('=')
                .filter(|(key, _)| *key == name)
                .map(|(_, value)| value)
        };
        self.words
            .split(' ')
            .find_map(keyed)
            .or_else(|| self.rest.and_then(keyed))
    }

    /// The whole number `name`, if given.
    ///
    /// # Errors
    /// [`BadArg`] with the parameter's name when it is not a number of `T`.
    pub fn number<T: TryFrom<i64>>(&self, name: &'static str) -> Result<Option<T>, BadArg> {
        self.get(name)
            .map(|text| {
                text.parse::<i64>()
                    .ok()
                    .and_then(|n| T::try_from(n).ok())
                    .ok_or(BadArg(name))
            })
            .transpose()
    }

    /// The whole number `name`, which must be given.
    ///
    /// # Errors
    /// [`BadArg`] when it is missing or not a number of `T`.
    pub fn required_number<T: TryFrom<i64>>(&self, name: &'static str) -> Result<T, BadArg> {
        self.number(name)?.ok_or(BadArg(name))
    }

    /// The value `name`, which must be given.
    ///
    /// # Errors
    /// [`BadArg`] when it is missing.
    pub fn required(&self, name: &'static str) -> Result<&'a str, BadArg> {
        self.get(name).ok_or(BadArg(name))
    }
}
