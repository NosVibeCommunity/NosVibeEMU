//! A command's answer as the `$` line shows it: its [`ChatForm`] rendered into chat lines (decision D171,
//! `docs/spec/toolkit/commands.md` §6). Only the `$` line reads this; MCP and the CLI answer the JSON unchanged.
//!
//! Every rendering ends with the chat's cut ([`crate::game::chat_lines`]): lines of at most [`WIDTH`] characters, at
//! most [`MAX_LINES`] of them, the last saying how much was left out.
//!
//! [`ChatForm`]: game_api::ChatForm

use crate::command::Command;
use crate::game::chat_lines;

/// The longest chat line, in characters: what the client shows on one line of its chat (`say`).
pub const WIDTH: usize = 120;

/// The most chat lines one answer takes: the rest is left out, the last line saying how much.
pub const MAX_LINES: usize = 20;

/// The chat lines of `command`'s answer `answer` (one JSON value as text; for a [`game_api::Reach::Every`] command,
/// the shards' answers joined), green in the chat.
///
/// For now every form reads as before decision D171: the answer's JSON cut into lines (an array of strings one per
/// line). The templates, lists, fields and the generic renderer replace it (task C.1).
#[must_use]
pub fn render(command: &Command, answer: &str) -> Vec<String> {
    let _ = command.chat;
    chat_lines(answer, WIDTH, MAX_LINES)
}

/// The chat lines of an error's text (red in the chat): the text cut into lines.
#[must_use]
pub fn error(text: &str) -> Vec<String> {
    chat_lines(text, WIDTH, MAX_LINES)
}
