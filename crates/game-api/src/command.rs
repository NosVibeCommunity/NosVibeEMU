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
    /// The role of the player who called it from the `$` line, on its own shard and on every other one (where the
    /// caller is [`Caller::Operator`]); `None` for the operator. For the commands that act on another player only up
    /// to the caller's role (`session.kick`: nobody acts on an equal or higher role, council R1-2).
    pub role: Option<Role>,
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
    /// A whole number (within `i64`) or one of these words (`off`). Unlike [`Self::Word`], a `$` line's word that is
    /// neither passes on to the next parameter (`$speed Alice`: no speed, the player Alice).
    NumberOr(&'static [&'static str]),
    /// `name:value` pairs joined by `,` (`hp:5,def:3`), one word. A `$` line's word without them passes on to the next
    /// parameter, as for [`Self::NumberOr`].
    Pairs,
    /// A character's name. In game, an optional one left out is the caller's own; a required one must be given.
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
    /// Whether it must be given (in game, an optional [`ParamKind::Player`] left out is the caller's own).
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
    /// How its answer reads in the chat of the `$` line ([`ChatForm`]); MCP and the CLI answer the JSON.
    pub chat: ChatForm,
    /// What runs.
    pub handler: CommandHandler,
}

/// How a command's answer reads in the in-game chat (decision D171, `docs/spec/toolkit/commands.md` §6). Plain data:
/// the command declares it, `control` renders it (`control::chat`) for the `$` line only, once the shards' answers
/// are joined (an [`Reach::Every`] command's answer is then the one array of every shard's elements). MCP and the CLI
/// answer the JSON unchanged.
///
/// Every rendering ends with the chat's cut: lines of at most 120 characters, at most 20 lines, the last saying how
/// much was left out.
///
/// # Templates
///
/// [`ChatForm::Template`] and the lines of a [`ChatList`] are templates: text with placeholders.
///
/// - `{path}` writes a field of the answer: a key (`{gold}`), or keys through nested objects (`{requested.to}`). A
///   string is written as it is, a number in full, `true`/`false` as such, an array of scalars comma-joined.
/// - Over an array (an [`Reach::Every`] answer given to a [`ChatForm::Template`], or a list's `head` and `foot` when
///   the list is the whole answer), `{count}` is its number of elements and `{sum.<field>}` the sum of that numeric
///   field over its elements (`Shout sent to {sum.reached:n} players.`).
/// - A format after `:` (`{path:format}`):
///   - `n`: a whole number with thousands separated by commas (`1,000`);
///   - `+n`: the same with its sign always (`+500`, `-20`, `+0`);
///   - `len`: an array's (or a string's) length (`{monsters:len}`);
///   - `list`: an array comma-joined (`a, b, c`);
///   - `onoff`, `yesno`: a boolean as `on`/`off`, `yes`/`no`;
///   - `utc`: microseconds since the Unix epoch as `2026-12-08 14:00 UTC` (no locale, a fixed civil-date function).
/// - `[...]` is an optional segment: dropped whole when a field it names is `null` or missing
///   (`"Teleported {player} to map {map} ({x}, {y})[ on channel {channel}]."`). Segments do not nest.
/// - `{{`, `}}`, `[[`, `]]` write a literal `{`, `}`, `[`, `]` (`"[[{vnum}]] {name}"` reads `[1] Practice Sword`).
///
/// A template that names a field the answer lacks (outside an optional segment), or that does not parse, renders
/// the [`ChatForm::Generic`] form instead, and `control` logs a warning once per command: a bug, not a crash. Each
/// command's form has a unit test rendering a recorded answer.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ChatForm {
    /// The generic rendering of any JSON, for tools (metrics, content, packets, fixtures): an object as `key: value`
    /// pairs joined by `, ` (nested objects flattened as `a.b`, `null` left out, arrays of scalars comma-joined),
    /// wrapped at 120 characters between pairs; an array as one line per element, each rendered the same way; a
    /// string as itself.
    Generic,
    /// One sentence (or a few lines: a `\n` in the template starts a new line) from the answer's fields; see the
    /// templates above. `"{player}'s gold: {gold:n} ({delta:+n})."` over `{"player":"Tester","gold":1000,"delta":500}`
    /// reads `Tester's gold: 1,000 (+500).`
    Template(&'static str),
    /// A list: an optional head line, one line per element, an optional foot line; see [`ChatList`].
    List(ChatList),
    /// The answer's field of this name, written by the handler for answers with several outcomes (`skill.learn`,
    /// `buff.apply`, `item.shell`, `audit.check`): a string is one line (a `\n` in it starts another), an array of
    /// strings one line each. `Field("text")` over `{"text":"Learned Cleave (240).","skill":240}` reads `Learned
    /// Cleave (240).`
    Field(&'static str),
    /// The answer is a JSON array of strings, one line each, already written for the chat by the handler
    /// (`stats.show`): when cut, the last line is the array's own last line if it starts with `...`, else how many
    /// lines were left out.
    Lines,
}

/// A list's chat form ([`ChatForm::List`]): build it with [`ChatList::new`] and the `const` setters.
///
/// The elements are the answer itself when it is an array (an [`Reach::Every`] list joined across the shards), or
/// the array at [`ChatList::of`] in an object answer (`{"text":"sword","count":3,"matches":[...],"more":0}`). Each
/// element renders [`ChatList::item`] as a template over that element (`{name}` is the element's `name`). `head` and
/// `foot` render over the answer: for an array answer, `{count}` and `{sum.<field>}`; for an object, its fields
/// (`{matches:len}` included). With no element, the chat shows `head` and then `empty`; `foot` only follows elements.
///
/// ```
/// use game_api::{ChatForm, ChatList};
/// const ONLINE: ChatForm = ChatForm::List(
///     ChatList::new("{name} lv {level}, ch {channel}, map {map} ({x}, {y})", "Nobody online.").head("{count} online:"),
/// );
/// const SEARCH: ChatForm = ChatForm::List(
///     ChatList::new("[[{vnum}]] {name}", "No match.")
///         .of("matches")
///         .head("{count} matches for \"{text}\":")
///         .foot("[... page={next_page} for more]"),
/// );
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ChatList {
    /// The path of the array in an object answer; `None`: the answer is the array.
    pub of: Option<&'static str>,
    /// The line before the elements, if any.
    pub head: Option<&'static str>,
    /// The line of one element.
    pub item: &'static str,
    /// The line instead of the elements when there is none (after `head`, if any).
    pub empty: &'static str,
    /// The line after the elements, if any (dropped when its optional segments drop it whole).
    pub foot: Option<&'static str>,
}

impl ChatList {
    /// A list whose answer is the array: `item` per element, `empty` without one; no head, no foot.
    #[must_use]
    pub const fn new(item: &'static str, empty: &'static str) -> Self {
        Self {
            of: None,
            head: None,
            item,
            empty,
            foot: None,
        }
    }

    /// The array is the field at `path` of an object answer.
    #[must_use]
    pub const fn of(self, path: &'static str) -> Self {
        Self { of: Some(path), ..self }
    }

    /// With a head line.
    #[must_use]
    pub const fn head(self, head: &'static str) -> Self {
        Self {
            head: Some(head),
            ..self
        }
    }

    /// With a foot line.
    #[must_use]
    pub const fn foot(self, foot: &'static str) -> Self {
        Self {
            foot: Some(foot),
            ..self
        }
    }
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
