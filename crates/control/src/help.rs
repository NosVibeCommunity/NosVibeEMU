//! `help` (decision D172, `docs/spec/toolkit/commands.md` §6a): the commands a caller may run, built into `control`
//! since only it knows the whole set and the caller's role.
//!
//! - In game: `$help` lists the caller's commands by topic, `$help <topic>` one topic with usages and summaries,
//!   `$help <command>` one command. A command above the caller's role answers as one that does not exist, so a player
//!   learns nothing of the higher commands (the reference server filters its help by the same checks).
//! - Over MCP and the CLI: the listing as JSON for the operator, every command of the mode.
//!
//! **Topics** come from the name's first segment ([`topic`]), fixed here: no command declares one.

use crate::args::usage;
use crate::chat::{MAX_LINES, WIDTH, fit};
use crate::command::{Command, Commands};
use game_api::{Access, ChatForm, CommandError, Param, ParamKind};
use serde_json::{Value, json};
use world::Role;

/// The help command's name.
pub const HELP: &str = "help";

/// Its parameters.
pub const PARAMS: &[Param] = &[Param::optional(
    "topic",
    ParamKind::Word,
    "a topic (world, character, items, ...) or a command",
)];

/// The help command, as `control` adds it to every set.
pub(crate) const fn command() -> Command {
    Command {
        name: HELP,
        aliases: &[],
        owner: "control",
        summary: "The commands you may run, by topic; `$help <topic>` lists one topic, `$help <command>` shows a \
                  command's usage.",
        params: PARAMS,
        access: Access {
            role: Role::Player,
            changes_state: false,
        },
        chat: ChatForm::Generic,
        run: crate::command::Run::Help,
    }
}

/// The topics, in the order `$help` lists them.
pub const TOPICS: [&str; 8] = [
    "World",
    "Character",
    "Items",
    "Combat",
    "Companions",
    "Social",
    "Accounts",
    "Server",
];

/// The topic of a command, by its name: the first segment, and for `player.*` the commands that move a player.
#[must_use]
pub fn topic(name: &str) -> &'static str {
    let first = name.split('.').next().unwrap_or(name);
    match (first, name) {
        (_, "player.teleport" | "player.goto" | "player.summon" | "player.position" | "player.unstuck")
        | ("channel" | "map" | "maps" | "session" | "sessions" | "players", _) => "World",
        ("player", _) => "Character",
        ("item" | "ground", _) => "Items",
        ("combat" | "skill" | "buff" | "monster" | "effect", _) => "Combat",
        ("mate" | "sp", _) => "Companions",
        ("chat" | "mail" | "group" | "friend" | "family" | "bazaar" | "npc", _) => "Social",
        ("account" | "audit", _) => "Accounts",
        _ => "Server",
    }
}

/// A role's name, as commands write it (`trial-gm`).
#[must_use]
pub const fn role_name(role: Role) -> &'static str {
    match role {
        Role::Player => "player",
        Role::Moderator => "moderator",
        Role::TrialGameMaster => "trial-gm",
        Role::GameMaster => "gm",
        Role::Administrator => "admin",
    }
}

/// The name a command is shown by in the chat: its first alias, else its name.
fn shown(command: &Command) -> &'static str {
    command.aliases.first().copied().unwrap_or(command.name)
}

/// The parameters of a usage line: `<required> [optional]`.
#[must_use]
pub fn params_usage(params: &[Param]) -> String {
    let full = usage("", params);
    full.trim_start().to_owned()
}

/// The JSON listing (MCP, the CLI): every command, or one topic's, or one command, for the operator.
///
/// # Errors
/// [`CommandError::NotFound`] for a word that is neither a topic nor a command.
pub(crate) fn listing(commands: &Commands, word: Option<&str>) -> Result<String, CommandError> {
    let entry = |c: &Command| {
        json!({
            "name": c.name,
            "aliases": c.aliases,
            "role": role_name(c.access.role),
            "usage": usage(c.name, c.params),
            "summary": c.summary,
            "topic": topic(c.name),
        })
    };
    let listed: Vec<Value> = match word {
        None => commands.iter().map(entry).collect(),
        Some(word) => match find_topic(word) {
            Some(wanted) => commands.iter().filter(|c| topic(c.name) == wanted).map(entry).collect(),
            None => vec![entry(commands.get(word).ok_or(CommandError::NotFound("command"))?)],
        },
    };
    Ok(json!({ "commands": listed }).to_string())
}

/// The topic named `word`, without case.
fn find_topic(word: &str) -> Option<&'static str> {
    TOPICS.into_iter().find(|t| t.eq_ignore_ascii_case(word))
}

/// The chat lines of `$help [word]` for a caller of `role` (`typed`: the name it typed for `help`): `Ok` the answer,
/// `Err` the red lines of a word that names nothing the caller may run.
pub(crate) fn chat(
    commands: &Commands,
    role: Role,
    typed: &str,
    word: Option<&str>,
) -> Result<Vec<String>, Vec<String>> {
    let visible = |c: &&Command| c.access.role <= role;
    let Some(word) = word else {
        return Ok(overview(commands.iter().filter(visible)));
    };
    if let Some(wanted) = find_topic(word) {
        let mut listed: Vec<&Command> = commands
            .iter()
            .filter(visible)
            .filter(|c| topic(c.name) == wanted)
            .collect();
        listed.sort_by_key(|c| shown(c));
        if !listed.is_empty() {
            return Ok(one_topic(wanted, &listed));
        }
    }
    match commands.get(word).filter(|c| c.access.role <= role) {
        Some(command) => Ok(one_command(command, word)),
        None => Err(vec![format!("{typed}: no command {word}")]),
    }
}

/// `$help`: a head, then a line per topic with the caller's commands by their shown name.
fn overview<'a>(visible: impl Iterator<Item = &'a Command>) -> Vec<String> {
    let visible: Vec<&Command> = visible.collect();
    let mut lines = vec![format!(
        "Your commands ({}); $help <command> or <topic> for more:",
        visible.len()
    )];
    for wanted in TOPICS {
        let mut names: Vec<&str> = visible
            .iter()
            .filter(|c| topic(c.name) == wanted)
            .map(|c| shown(c))
            .collect();
        if names.is_empty() {
            continue;
        }
        names.sort_unstable();
        lines.push(format!("{wanted}: {}", names.join(", ")));
    }
    // Wrapped at the width; past the limit, the last line points at the topics.
    let wrapped = fit(lines, Vec::new());
    if wrapped.len() == MAX_LINES && wrapped.last().is_some_and(|l| l.starts_with("... (")) {
        let mut cut = wrapped;
        cut.pop();
        cut.push("... $help <topic> for the rest".to_owned());
        return cut;
    }
    wrapped
}

/// `$help <topic>`: a head, then one line per command: `$<name> <usage> - <summary>`, cut at the width.
fn one_topic(wanted: &str, listed: &[&Command]) -> Vec<String> {
    let mut lines = vec![format!("{wanted} ({}):", listed.len())];
    for command in listed {
        let usage = params_usage(command.params);
        let mut line = format!("${}", shown(command));
        if !usage.is_empty() {
            line.push(' ');
            line.push_str(&usage);
        }
        line.push_str(" - ");
        line.push_str(first_sentence(command.summary));
        lines.push(cut_at(&line, WIDTH));
    }
    fit(lines, Vec::new())
}

/// `$help <command>`: its usage as typed, its summary, its other names and role, a line per parameter.
fn one_command(command: &Command, typed: &str) -> Vec<String> {
    let typed = typed.to_ascii_lowercase();
    let usage = params_usage(command.params);
    let mut lines = vec![if usage.is_empty() {
        format!("${typed}")
    } else {
        format!("${typed} {usage}")
    }];
    lines.push(command.summary.to_owned());
    let others: Vec<&str> = command
        .aliases
        .iter()
        .copied()
        .chain(core::iter::once(command.name))
        .filter(|name| *name != typed)
        .collect();
    let role = role_name(command.access.role);
    lines.push(if others.is_empty() {
        format!("Role: {role}.")
    } else {
        format!("Also: {}. Role: {role}.", others.join(", "))
    });
    for param in command.params {
        let line = match param.kind {
            ParamKind::Choice(choices) | ParamKind::NumberOr(choices) => {
                format!("{}: {} ({})", param.name, param.summary, choices.join(", "))
            }
            _ => format!("{}: {}", param.name, param.summary),
        };
        lines.push(line);
    }
    fit(lines, Vec::new())
}

/// The first sentence of a summary (up to its first `. `), whole when it has one.
fn first_sentence(summary: &str) -> &str {
    summary
        .find(". ")
        .map_or(summary, |at| summary.get(..=at).unwrap_or(summary))
}

/// A line cut at `width` characters, `...` marking the cut.
fn cut_at(line: &str, width: usize) -> String {
    if line.chars().count() <= width {
        return line.to_owned();
    }
    let mut cut: String = line.chars().take(width.saturating_sub(3)).collect();
    cut.push_str("...");
    cut
}
