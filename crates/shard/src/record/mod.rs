//! The recorder at the shard inbox (D25, `docs/spec/toolkit/recorder.md`): a [`Recording`] is one shard's total
//! order — the content it ran on, a [`Snapshot`] of the shard when the recording started, then every message with its
//! [`GameTime`], every run of timers and ticks that fired something, every flush and every take of the shard's
//! messages by the host (empty ones too), and what the shard sent: each packet to each session (as text) and each
//! message to the host.
//!
//! A shard restored from the snapshot ([`crate::Shard::restore`]) and fed the same messages at the same times sends
//! the same packets and messages: `testkit`'s replay checks it event by event, so a bug seen on a live server becomes
//! a failing test in the simulator.
//!
//! A content commit is recorded where the shard took it, with the files that changed ([`Event::Content`]), and the
//! reconcile work it queued where the host ran it ([`Event::Reconciles`]): a replay applies the same change sets to
//! the content it started from, so a recording runs across any number of reloads and rollbacks (D46).
//!
//! Recording costs nothing while it is off (one branch per call). While it is on it allocates (every event is kept),
//! up to [`RECORDING_LIMIT`] bytes of memory for its events; beyond it the recording stops growing and says it was
//! cut.

mod format;
mod replay;
mod snapshot;

pub use format::{FORMAT_VERSION, FormatError, FormatErrorKind, MAGIC, event_text};
pub use replay::{Divergence, ReplayError, Replayed, replay};
pub use snapshot::{
    BuffState, InstanceState, PinState, PlayerState, PopulationState, RestoreError, Snapshot, SnapshotError,
    TimerState, WindowState,
};

use crate::message::{Inbound, Outbound};
use content::{ChangeSet, Content, ContentVersion};
use ids::ChannelId;
use proto::Codepage;
use proto::channel::pack;
#[cfg(doc)]
use world::OUTPUT_LIMIT;
use world::items::ItemsSnapshot;
use world::{GameTime, SessionId};

/// The most bytes of memory a recording's events take (their slots and what they own; the file is about half this):
/// an hour of a busy shard is far less.
pub const RECORDING_LIMIT: usize = 64 * 1024 * 1024;

/// What a recording was made on, so a replay can refuse other content: the content's version when it started, its
/// size, and the digest of every definition and grid cell ([`Content::digest`]). The version alone says little (every
/// server starts at version 1), and the size misses an edit that keeps it.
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
    /// The digest of the definitions and grids ([`Content::digest`]).
    pub digest: u64,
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
            digest: content.digest(),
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
    /// The wall-clock time of game time zero ([`crate::ShardConfig::wall_start_us`]; `0` in a recording made before
    /// Phase 8's task 8.3, which wrote none).
    pub wall_start_us: i64,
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
    /// The host flushed the step's output; the packets follow as [`Event::Output`]. Recorded at every flush, also
    /// one with nothing to send: a replay that sends something there differs at once.
    Flush,
    /// A packet sent to a session, as the client reads it.
    Output {
        /// The session.
        session: SessionId,
        /// The packet's text.
        line: Box<str>,
    },
    /// The host took the shard's messages ([`crate::Shard::drain_outbound`]); they follow as [`Event::Outbound`].
    /// Recorded at every take, also one with nothing to take, like [`Event::Flush`].
    Take,
    /// A message to the host ([`Outbound`]), as its debug text.
    Outbound(Box<str>),
    /// The shard took a content commit ([`Inbound::Commit`]) at `at`: the version it switched to and the files that
    /// turn the version it ran on into it (`ChangeSet::between` their sources), which a replay prepares again.
    Content {
        /// The time the host gave.
        at: GameTime,
        /// The version committed.
        version: ContentVersion,
        /// Its digest ([`Content::digest`]).
        digest: u64,
        /// The files that changed, added or removed.
        changes: ChangeSet,
    },
    /// The host ran the reconcile work of a commit at `at` ([`crate::Shard::run_reconciles`]), and some waited.
    Reconciles {
        /// The time.
        at: GameTime,
    },
}

impl Event {
    /// The heap bytes it owns beyond its own size (its lines, a message's texts).
    fn heap_bytes(&self) -> usize {
        match self {
            Self::Message { message, lines, .. } => {
                let message = match message {
                    Inbound::Command { name, args, .. } => name.len() + args.len(),
                    // The name, and the items, tattoos and events it enters with (boxed).
                    Inbound::Enter { character, .. } => {
                        character.name.len() + size_of::<ItemsSnapshot>() + character.items.heap_bytes()
                    }
                    Inbound::ItemIds { runs } => size_of_val(&**runs),
                    Inbound::ItemBlock { vnums, .. } => size_of_val(&**vnums),
                    _ => 0,
                };
                message + lines.capacity() * size_of::<Box<str>>() + lines.iter().map(|line| line.len()).sum::<usize>()
            }
            Self::Timers { .. } | Self::Ticks { .. } | Self::Reconciles { .. } | Self::Flush | Self::Take => 0,
            Self::Output { line, .. } => line.len(),
            Self::Outbound(text) => text.len(),
            // The bytes are shared with the content versions, but the recording keeps them alive after those are
            // released, so they count: a change of every grid is tens of megabytes.
            Self::Content { changes, .. } => changes
                .iter()
                .map(|(path, bytes)| CHANGE_ENTRY_BYTES + path.len() + bytes.map_or(0, |bytes| bytes.len()))
                .sum(),
        }
    }
}

/// What one file of a recorded change set costs beyond its path and bytes: its entry in the map, roughly.
const CHANGE_ENTRY_BYTES: usize = 64;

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
///
/// Its memory is bounded by its limit: the events' own slots in the list (the list grows by doubling, under the
/// recorder's control, and the slots it would grow to count), plus the heap bytes each event owns. Beyond that it holds
/// the snapshot it started from (a few hundred bytes per player) and two scratch buffers as large as the largest packet
/// read back (at most [`OUTPUT_LIMIT`] each): no state per session.
#[derive(Debug)]
pub(crate) struct Recorder {
    header: RecordingHeader,
    snapshot: Snapshot,
    events: Vec<Event>,
    /// The heap bytes the events own ([`Event::heap_bytes`]).
    event_heap: usize,
    limit: usize,
    truncated: bool,
    /// Scratch: one packet's text, unpacked.
    packet: Vec<u8>,
    /// Scratch: one packet's text, decoded from its codepage.
    text: String,
}

/// The fewest event slots the list grows to.
const MIN_EVENT_SLOTS: usize = 16;

impl Recorder {
    pub(crate) fn new(header: RecordingHeader, snapshot: Snapshot, limit: usize) -> Self {
        Self {
            header,
            snapshot,
            events: Vec::new(),
            event_heap: 0,
            limit,
            truncated: false,
            packet: Vec::new(),
            text: String::new(),
        }
    }

    /// The bytes the events take: their slots in the list (its capacity) and what they own. The limit bounds it.
    pub(crate) const fn kept_bytes(&self) -> usize {
        self.events.capacity() * size_of::<Event>() + self.event_heap
    }

    /// Appends an event, unless the recording reached its limit. The list grows by doubling here, so what it would
    /// grow to is counted before it grows, and the point where a recording is cut depends only on its events. A
    /// doubling that would pass the limit grows to the slots that still fit instead, so the limit is used whatever
    /// an event's size.
    pub(crate) fn push(&mut self, event: Event) {
        if self.truncated {
            return;
        }
        let heap = event.heap_bytes();
        let fits = |slots: usize| {
            slots
                .checked_mul(size_of::<Event>())
                .and_then(|slots| slots.checked_add(self.event_heap + heap))
                .is_some_and(|kept| kept <= self.limit)
        };
        let slots = if self.events.len() < self.events.capacity() {
            self.events.capacity()
        } else {
            let doubled = (self.events.capacity() * 2).max(MIN_EVENT_SLOTS);
            if fits(doubled) {
                doubled
            } else {
                // The most slots the rest of the limit holds; at least one more than now, or the recording ends.
                self.limit
                    .saturating_sub(self.event_heap + heap)
                    .checked_div(size_of::<Event>())
                    .unwrap_or(0)
            }
        };
        if slots <= self.events.len() || !fits(slots) {
            self.truncated = true;
            return;
        }
        if slots > self.events.capacity() {
            self.events.reserve_exact(slots - self.events.len());
        }
        self.event_heap += heap;
        self.events.push(event);
    }

    /// A content commit taken at `at`: the shard ran on `previous` and switches to `next`.
    pub(crate) fn content(&mut self, at: GameTime, previous: &Content, next: &Content) {
        if self.truncated {
            return;
        }
        self.push(Event::Content {
            at,
            version: next.version(),
            digest: next.digest(),
            changes: ChangeSet::between(previous.source(), next.source()),
        });
    }

    /// A message handled at `at`.
    pub(crate) fn message(&mut self, at: GameTime, message: &Inbound, mut lines: Vec<Box<str>>) {
        if self.truncated {
            return;
        }
        lines.shrink_to_fit();
        self.push(Event::Message {
            at,
            message: message.clone(),
            lines,
        });
    }

    /// The packets of one session's flushed bytes (whole packed packets), read as its client reads them. Bytes that
    /// do not read (a bug in the output) are recorded as such, so a replay still compares them.
    pub(crate) fn output(&mut self, session: SessionId, codepage: Codepage, bytes: &[u8]) {
        let mut rest = bytes;
        while !rest.is_empty() && !self.truncated {
            // Walk the chunk headers to the end byte: a literal chunk's body may hold the end byte's value.
            let mut at = 0;
            let end = loop {
                match rest.get(at) {
                    Some(&pack::END) => break Some(at),
                    Some(&header) => at += 1 + pack::chunk_body_len(header),
                    None => break None,
                }
            };
            let Some(end) = end.filter(|&end| end < rest.len()) else {
                let line = format!("<unreadable output: {} bytes>", rest.len());
                self.push(Event::Output {
                    session,
                    line: line.into_boxed_str(),
                });
                return;
            };
            let (packed, tail) = rest.split_at(end);
            rest = tail.get(1..).unwrap_or_default();
            self.packet.clear();
            pack::unpack(packed, &mut self.packet);
            self.text.clear();
            codepage.decode_into(&self.packet, &mut self.text);
            let line = self.text.as_str().into();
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
