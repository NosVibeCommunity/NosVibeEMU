//! The recorder at the shard inbox (D25, `docs/spec/toolkit/recorder.md`): a [`Recording`] is one shard's total
//! order — the content it ran on, a [`Snapshot`] of the shard when the recording started, then every message with its
//! [`GameTime`], every run of timers and ticks that fired something, and what the shard sent: each packet to each
//! session (as text) and each message to the host.
//!
//! A shard restored from the snapshot ([`crate::Shard::restore`]) and fed the same messages at the same times sends
//! the same packets and messages: `testkit`'s replay checks it event by event, so a bug seen on a live server becomes
//! a failing test in the simulator.
//!
//! Recording costs nothing while it is off (one branch per call). While it is on it allocates (every event is kept),
//! up to [`RECORDING_LIMIT`] bytes of events; beyond it the recording stops growing and says it was cut.

mod format;
mod replay;
mod snapshot;

pub use format::{FORMAT_VERSION, FormatError, FormatErrorKind, MAGIC, event_text};
pub use replay::{Divergence, ReplayError, Replayed, replay};
pub use snapshot::{InstanceState, PlayerState, RestoreError, Snapshot, SnapshotError, TimerState};

use crate::message::{Inbound, Outbound};
use content::Content;
use ids::ChannelId;
use proto::Codepage;
use proto::channel::ChannelDecoder;
use std::collections::BTreeMap;
use world::{GameTime, OUTPUT_LIMIT, SessionId};

/// The most bytes of events a recording keeps (its text is about this size): an hour of a busy shard is far less.
pub const RECORDING_LIMIT: usize = 64 * 1024 * 1024;

/// What a recording was made on, so a replay can refuse other content: the content's version and its size. The
/// version alone says nothing before live reload (Phase 3: every server starts at version 1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ContentStamp {
    /// The content version.
    pub version: u64,
    /// How many maps.
    pub maps: usize,
    /// How many portals.
    pub portals: usize,
    /// The bytes of grid cells ([`Content::grid_bytes`]).
    pub grid_bytes: usize,
}

impl ContentStamp {
    /// The stamp of `content`.
    #[must_use]
    pub fn of(content: &Content) -> Self {
        Self {
            version: content.version().get(),
            maps: content.maps().len(),
            portals: content.portals().len(),
            grid_bytes: content.grid_bytes(),
        }
    }
}

/// The shard a recording was made on.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecordingHeader {
    /// The content.
    pub content: ContentStamp,
    /// The shard's number.
    pub shard: u16,
    /// Its channels.
    pub channels: Vec<ChannelId>,
    /// The world's seed (the generator itself is in the snapshot).
    pub seed: u64,
    /// The tick of active maps, in milliseconds.
    pub tick_ms: u32,
}

/// One entry of a recording, in the order it happened.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Event {
    /// An inbox message handled at `at`; for [`Inbound::Packets`], the lines the shard took from the session's queue.
    Message {
        /// The time the host gave.
        at: GameTime,
        /// The message.
        message: Inbound,
        /// The lines of a [`Inbound::Packets`] (empty for the others).
        lines: Vec<Box<str>>,
    },
    /// The host ran the due timers at `at`, and some fired.
    Timers {
        /// The time.
        at: GameTime,
    },
    /// The host ticked the active maps at `at`, and a tick was due.
    Ticks {
        /// The time.
        at: GameTime,
    },
    /// The host flushed the step's output; the packets follow as [`Event::Output`].
    Flush,
    /// A packet sent to a session, as the client reads it.
    Output {
        /// The session.
        session: SessionId,
        /// The packet's text.
        line: Box<str>,
    },
    /// A message to the host ([`Outbound`]), as its debug text.
    Outbound(Box<str>),
}

impl Event {
    /// About how many bytes it takes in the file (the limit counts these).
    fn size(&self) -> usize {
        match self {
            Self::Message { message, lines, .. } => {
                let extra = match message {
                    Inbound::Command { name, args, .. } => name.len() + args.len(),
                    Inbound::Enter { character, .. } => character.name.len(),
                    _ => 0,
                };
                64 + extra + lines.iter().map(|line| line.len() + 3).sum::<usize>()
            }
            Self::Timers { .. } | Self::Ticks { .. } | Self::Flush => 16,
            Self::Output { line, .. } => line.len() + 24,
            Self::Outbound(text) => text.len() + 3,
        }
    }
}

/// One shard's recording (see the module documentation).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Recording {
    /// What it was made on.
    pub header: RecordingHeader,
    /// The shard when it started.
    pub snapshot: Snapshot,
    /// What happened, in order.
    pub events: Vec<Event>,
    /// Whether it stopped growing at [`RECORDING_LIMIT`]: the events are then a prefix of what happened.
    pub truncated: bool,
}

/// Why the shard refused to start a recording.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RecordError {
    /// A recording runs already.
    AlreadyRecording,
    /// The shard's state cannot be captured now ([`SnapshotError`]).
    Snapshot(SnapshotError),
}

impl core::fmt::Display for RecordError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::AlreadyRecording => f.write_str("a recording runs already"),
            Self::Snapshot(error) => error.fmt(f),
        }
    }
}

impl std::error::Error for RecordError {}

/// The recorder inside a shard while a recording runs.
#[derive(Debug)]
pub(crate) struct Recorder {
    header: RecordingHeader,
    snapshot: Snapshot,
    events: Vec<Event>,
    bytes: usize,
    limit: usize,
    truncated: bool,
    /// Each session's reader of the packed output, kept across flushes like a client's.
    decoders: BTreeMap<SessionId, ChannelDecoder>,
    text: String,
}

impl Recorder {
    pub(crate) fn new(header: RecordingHeader, snapshot: Snapshot, limit: usize) -> Self {
        Self {
            header,
            snapshot,
            events: Vec::new(),
            bytes: 0,
            limit,
            truncated: false,
            decoders: BTreeMap::new(),
            text: String::new(),
        }
    }

    /// Appends an event, unless the recording reached its limit.
    pub(crate) fn push(&mut self, event: Event) {
        if self.truncated {
            return;
        }
        let size = event.size();
        if self.bytes + size > self.limit {
            self.truncated = true;
            return;
        }
        self.bytes += size;
        self.events.push(event);
    }

    /// A message handled at `at`.
    pub(crate) fn message(&mut self, at: GameTime, message: &Inbound, lines: Vec<Box<str>>) {
        self.push(Event::Message {
            at,
            message: message.clone(),
            lines,
        });
    }

    /// The packets of one session's flushed bytes, read as its client reads them. Bytes that do not read (a bug in
    /// the output) are recorded as such, so a replay still compares them.
    pub(crate) fn output(&mut self, session: SessionId, codepage: Codepage, bytes: &[u8]) {
        if self.truncated {
            return;
        }
        let decoder = self
            .decoders
            .entry(session)
            .or_insert_with(|| ChannelDecoder::from_server(OUTPUT_LIMIT + 1024));
        let mut lines = Vec::new();
        if decoder.feed(bytes).is_err() {
            lines.push(format!("<unreadable output: {} bytes>", bytes.len()).into_boxed_str());
        }
        loop {
            match decoder.next_packet() {
                Ok(Some(packet)) => {
                    self.text.clear();
                    codepage.decode_into(packet, &mut self.text);
                    lines.push(self.text.as_str().into());
                }
                Ok(None) => break,
                Err(_) => {
                    lines.push("<unreadable packet>".into());
                    break;
                }
            }
        }
        for line in lines {
            self.push(Event::Output { session, line });
        }
    }

    /// A message to the host.
    pub(crate) fn outbound(&mut self, message: &Outbound) {
        if self.truncated {
            return;
        }
        self.push(Event::Outbound(format!("{message:?}").into_boxed_str()));
    }

    pub(crate) fn finish(self) -> Recording {
        Recording {
            header: self.header,
            snapshot: self.snapshot,
            events: self.events,
            truncated: self.truncated,
        }
    }

    /// The snapshot it started from.
    pub(crate) const fn snapshot(&self) -> &Snapshot {
        &self.snapshot
    }

    /// How many events so far.
    pub(crate) fn len(&self) -> usize {
        self.events.len()
    }
}
