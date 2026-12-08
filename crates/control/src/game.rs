//! The in-game front end: the `$` lines the world hands over ([`GameCommand`]), run one task each, answered through
//! the world as chat lines (rendered by [`crate::chat`], cut by [`chat_lines`]; `runtime` writes each in a `say`).

use crate::command::PlayerCaller;
use crate::service::{Control, GameAnswer};
use std::fmt;
use std::sync::Arc;
use tokio::sync::{Semaphore, mpsc};

/// The `$` lines the world may hold for the front end at once; beyond, the player is told to try again.
pub const GAME_QUEUE: usize = 64;

/// The `$` lines that run at once (a `wait.*` command may wait a while).
pub const GAME_CALLS: usize = 16;

/// How the world answers the player: called once, from the front end's task.
pub type GameReply = Box<dyn FnOnce(GameAnswer) + Send>;

/// A `$` line from the world.
pub struct GameCommand {
    /// Who typed it.
    pub caller: PlayerCaller,
    /// The line, `$` first (`^` as the client sent it).
    pub line: Box<str>,
    /// How to answer.
    pub reply: GameReply,
}

impl fmt::Debug for GameCommand {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("GameCommand")
            .field("caller", &self.caller)
            .field("line", &self.line)
            .finish_non_exhaustive()
    }
}

/// Runs the `$` lines that come in on `lines` until every sender is gone, [`GAME_CALLS`] at once.
pub async fn serve_game_lines(control: Arc<Control>, mut lines: mpsc::Receiver<GameCommand>) {
    let running = Arc::new(Semaphore::new(GAME_CALLS));
    while let Some(command) = lines.recv().await {
        let Ok(permit) = Arc::clone(&running).acquire_owned().await else {
            break;
        };
        let control = Arc::clone(&control);
        tokio::spawn(async move {
            let GameCommand { caller, line, reply } = command;
            let answer = control.game_line(caller, &line).await;
            reply(answer);
            drop(permit);
        });
    }
}

/// An answer cut into chat lines of at most `width` characters, at most `max_lines` of them (the last says how much
/// was left out). The chat shows one line per `say`. An answer that is a JSON array of strings (`stats.show`) is
/// those lines, each cut the same way; the limit is applied after the cut, and when lines are left out the last line
/// is the notice: the array's own last line when it is one (`...`, as `stats.show` ends a list it cut), else how many
/// lines were left out (council P4B, Y16). Any other answer is its text.
#[must_use]
pub fn chat_lines(text: &str, width: usize, max_lines: usize) -> Vec<String> {
    let lines: Option<Vec<String>> = match serde_json::from_str::<serde_json::Value>(text) {
        Ok(serde_json::Value::Array(items)) if !items.is_empty() => items
            .into_iter()
            .map(|item| match item {
                serde_json::Value::String(line) => Some(line),
                _ => None,
            })
            .collect(),
        _ => None,
    };
    let Some(lines) = lines else {
        return cut(text, width, max_lines);
    };
    let mut out = Vec::new();
    for line in &lines {
        out.extend(cut(line, width, usize::MAX));
    }
    if out.len() > max_lines {
        let kept = max_lines.saturating_sub(1);
        let notice = match lines.last() {
            Some(last) if last.starts_with("...") => last.clone(),
            _ => format!("... ({} more lines)", out.len() - kept),
        };
        out.truncate(kept);
        if max_lines > 0 {
            out.push(notice);
        }
    }
    out
}

/// One text cut into lines of at most `width` characters, at most `max_lines` of them.
fn cut(text: &str, width: usize, max_lines: usize) -> Vec<String> {
    let width = width.max(1);
    let mut lines = Vec::new();
    let mut rest = text.trim();
    while !rest.is_empty() {
        if lines.len() + 1 == max_lines && rest.chars().count() > width {
            lines.push(format!("... ({} more characters)", rest.chars().count()));
            break;
        }
        let end = rest.char_indices().nth(width).map_or(rest.len(), |(at, _)| at);
        let (line, after) = rest.split_at(end);
        lines.push(line.to_owned());
        rest = after;
    }
    lines
}
