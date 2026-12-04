//! The log's recent lines, for `wait.log` (`docs/spec/toolkit/commands.md`, "Logs"): a `tracing` layer keeps the
//! events the log prints in a bounded buffer with line numbers, so an agent waits for a line without reading the
//! process's standard error.

use serde_json::{Value, json};
use std::collections::VecDeque;
use std::fmt::{self, Write as _};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use tokio::sync::oneshot;
use tracing::field::{Field, Visit};
use tracing::{Event, Level, Subscriber};
use tracing_subscriber::layer::{Context, Layer};

/// The most lines kept; older ones are dropped.
pub const LOG_LINES: usize = 1024;

/// The most bytes of text kept; older lines are dropped.
pub const LOG_BYTES: usize = 256 * 1024;

/// The longest line kept, in bytes; the rest of a longer one is cut.
pub const LOG_LINE_BYTES: usize = 4096;

/// The most `wait.log` calls waiting at once.
pub const LOG_WAITERS: usize = 16;

/// One line of the log.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LogLine {
    /// Its number, from 1.
    pub seq: u64,
    /// Its level.
    pub level: Level,
    /// Where it comes from (the module path).
    pub target: &'static str,
    /// The message, then the fields as `name=value`.
    pub text: Box<str>,
}

impl LogLine {
    /// Whether `text` is in the line: its level (`WARN`), its target or its message and fields.
    #[must_use]
    pub fn holds(&self, text: &str) -> bool {
        self.text.contains(text) || self.target.contains(text) || self.level.as_str().contains(text)
    }

    /// The line as an answer.
    #[must_use]
    pub fn to_json(&self) -> Value {
        json!({ "seq": self.seq, "level": self.level.as_str(), "target": self.target, "text": self.text })
    }
}

/// Every `wait.log` place is taken.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TooManyWaiters;

struct Waiter {
    text: Box<str>,
    after: u64,
    reply: oneshot::Sender<LogLine>,
}

#[derive(Default)]
struct State {
    lines: VecDeque<LogLine>,
    bytes: usize,
    last: u64,
    waiters: Vec<Waiter>,
}

/// The recent lines of the log. Shared by the layer that fills it and the command that reads it.
#[derive(Default)]
pub struct LogRing {
    state: Mutex<State>,
}

impl fmt::Debug for LogRing {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("LogRing")
            .field("last", &self.last())
            .finish_non_exhaustive()
    }
}

impl LogRing {
    /// An empty ring.
    #[must_use]
    pub fn new() -> Arc<Self> {
        Arc::new(Self::default())
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // Nothing panics while holding the lock.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }

    /// The layer that fills the ring with every event the subscriber lets through.
    #[must_use]
    pub fn layer(self: &Arc<Self>) -> LogLayer {
        LogLayer(Arc::clone(self))
    }

    /// The number of the last line (0: none yet).
    #[must_use]
    pub fn last(&self) -> u64 {
        self.state().last
    }

    /// Keeps a line, and answers the waiters it matches.
    pub fn record(&self, level: Level, target: &'static str, text: &str) {
        let mut state = self.state();
        state.last += 1;
        let line = LogLine {
            seq: state.last,
            level,
            target,
            text: text.into(),
        };
        let mut index = 0;
        while let Some(waiter) = state.waiters.get(index) {
            if waiter.reply.is_closed() {
                state.waiters.swap_remove(index);
            } else if line.seq > waiter.after && line.holds(&waiter.text) {
                let waiter = state.waiters.swap_remove(index);
                let _ = waiter.reply.send(line.clone());
            } else {
                index += 1;
            }
        }
        state.bytes += line.text.len();
        state.lines.push_back(line);
        while state.lines.len() > LOG_LINES || state.bytes > LOG_BYTES {
            let Some(oldest) = state.lines.pop_front() else { break };
            state.bytes -= oldest.text.len();
        }
    }

    /// Answers with the first line kept after `after` that holds `text`; else waits for one.
    ///
    /// # Errors
    /// [`TooManyWaiters`] when [`LOG_WAITERS`] are waiting already.
    pub fn wait(&self, text: &str, after: u64, reply: oneshot::Sender<LogLine>) -> Result<(), TooManyWaiters> {
        let mut state = self.state();
        let found = state
            .lines
            .iter()
            .find(|line| line.seq > after && line.holds(text))
            .cloned();
        if let Some(found) = found {
            let _ = reply.send(found);
            return Ok(());
        }
        state.waiters.retain(|waiter| !waiter.reply.is_closed());
        if state.waiters.len() >= LOG_WAITERS {
            return Err(TooManyWaiters);
        }
        state.waiters.push(Waiter {
            text: text.into(),
            after,
            reply,
        });
        Ok(())
    }
}

/// The `tracing` layer of a [`LogRing`].
#[derive(Debug)]
pub struct LogLayer(Arc<LogRing>);

impl<S: Subscriber> Layer<S> for LogLayer {
    fn on_event(&self, event: &Event<'_>, _: Context<'_, S>) {
        let mut text = Text::default();
        event.record(&mut text);
        let metadata = event.metadata();
        self.0.record(*metadata.level(), metadata.target(), &text.0);
    }
}

/// An event's message and fields as one line, at most [`LOG_LINE_BYTES`].
#[derive(Default)]
struct Text(String);

impl Text {
    fn push(&mut self, name: &str, value: fmt::Arguments<'_>) {
        if self.0.len() >= LOG_LINE_BYTES {
            return;
        }
        if !self.0.is_empty() {
            self.0.push(' ');
        }
        if name != "message" {
            self.0.push_str(name);
            self.0.push('=');
        }
        let _ = self.0.write_fmt(value);
        if self.0.len() > LOG_LINE_BYTES {
            let mut end = LOG_LINE_BYTES;
            while !self.0.is_char_boundary(end) {
                end -= 1;
            }
            self.0.truncate(end);
        }
    }
}

impl Visit for Text {
    fn record_str(&mut self, field: &Field, value: &str) {
        self.push(field.name(), format_args!("{value}"));
    }

    fn record_debug(&mut self, field: &Field, value: &dyn fmt::Debug) {
        self.push(field.name(), format_args!("{value:?}"));
    }
}
