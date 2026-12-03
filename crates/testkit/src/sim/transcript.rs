//! [`Transcript`]: what every fake client sent and received, in order, with the virtual time.

use core::fmt;
use world::{GameTime, SessionId};

/// One line of a transcript.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    /// When.
    pub at: GameTime,
    /// The client.
    pub session: SessionId,
    /// What happened.
    pub what: Direction,
    /// The packet's text, or why the connection closed.
    pub text: String,
}

/// What a transcript line records.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    /// The client sent the packet.
    Sent,
    /// The client received the packet.
    Received,
    /// The connection closed.
    Closed,
}

/// Every packet every client sent and received, in the order the simulator handled them. Rendered as text, one line
/// per packet (`[  12.345] #1 > walk 3 4`, `<` for received, `x` for a closed connection), it is what golden files
/// hold and what the run-twice check compares.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Transcript {
    entries: Vec<Entry>,
}

/// Where two transcripts first differ.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Divergence {
    /// The line number, from 1.
    pub line: usize,
    /// The first transcript's line there (`None`: it ended).
    pub first: Option<String>,
    /// The second transcript's line there (`None`: it ended).
    pub second: Option<String>,
}

impl fmt::Display for Divergence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let show = |line: &Option<String>| line.clone().unwrap_or_else(|| "(end)".to_owned());
        write!(
            f,
            "the transcripts differ at line {}:\n  first:  {}\n  second: {}",
            self.line,
            show(&self.first),
            show(&self.second)
        )
    }
}

impl std::error::Error for Divergence {}

impl Transcript {
    pub(crate) fn push(&mut self, at: GameTime, session: SessionId, what: Direction, text: &str) {
        self.entries.push(Entry {
            at,
            session,
            what,
            text: text.to_owned(),
        });
    }

    /// Its entries.
    #[must_use]
    pub fn entries(&self) -> &[Entry] {
        &self.entries
    }

    /// The lines of one client, without time or session: what it sent (`> `) and received (`< `).
    #[must_use]
    pub fn of(&self, session: SessionId) -> Vec<String> {
        self.entries
            .iter()
            .filter(|e| e.session == session)
            .map(|e| format!("{} {}", e.what.mark(), e.text))
            .collect()
    }

    /// The whole transcript as text.
    #[must_use]
    pub fn render(&self) -> String {
        self.to_string()
    }

    /// Where `other` first differs from this one, if anywhere.
    #[must_use]
    pub fn divergence(&self, other: &Self) -> Option<Divergence> {
        let first = self.render();
        let second = other.render();
        let (mut a, mut b) = (first.lines(), second.lines());
        let mut line = 0;
        loop {
            line += 1;
            match (a.next(), b.next()) {
                (None, None) => return None,
                (x, y) if x == y => {}
                (x, y) => {
                    return Some(Divergence {
                        line,
                        first: x.map(str::to_owned),
                        second: y.map(str::to_owned),
                    });
                }
            }
        }
    }
}

impl Direction {
    const fn mark(self) -> char {
        match self {
            Self::Sent => '>',
            Self::Received => '<',
            Self::Closed => 'x',
        }
    }
}

impl fmt::Display for Transcript {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for entry in &self.entries {
            let ms = entry.at.as_millis();
            writeln!(
                f,
                "[{:>5}.{:03}] #{} {} {}",
                ms / 1000,
                ms % 1000,
                entry.session.get(),
                entry.what.mark(),
                entry.text
            )?;
        }
        Ok(())
    }
}
