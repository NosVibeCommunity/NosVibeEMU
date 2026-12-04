//! [`replay`]: runs a [`Recording`] on a shard restored from its snapshot and checks, event by event, that it does
//! what the recorded shard did (`docs/spec/toolkit/recorder.md`, "Replay").
//!
//! The restored shard records itself while it replays; the two recordings must be equal. Messages are fed at their
//! recorded times, timers and ticks run where the host ran them, the output is flushed where the host flushed it and
//! the shard's messages are taken where the host took them, so even the grouping of the output is the recorded one.

use super::{ContentStamp, Event, Recording, RestoreError, event_text};
use crate::config::ShardConfig;
use crate::message::{PacketBatch, PacketQueues};
use crate::record::RecordError;
use crate::shard::Shard;
use content::Content;
use core::fmt;
use game_api::Registry;
use std::sync::Arc;
use world::SessionId;

/// A replay that did what the recording says.
#[derive(Debug)]
pub struct Replayed {
    /// The events compared.
    pub events: usize,
    /// The packets sent, all sessions together.
    pub packets: usize,
    /// The replayed shard's own recording.
    pub recording: Recording,
}

/// The first event where a replay differs from its recording.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Divergence {
    /// Its index in the events, from 0.
    pub index: usize,
    /// The recorded event (as in the file); `None` when the replay did more.
    pub expected: Option<String>,
    /// What the replay did instead; `None` when it did less.
    pub found: Option<String>,
}

impl fmt::Display for Divergence {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let show = |event: &Option<String>| event.clone().unwrap_or_else(|| "(nothing)".to_owned());
        write!(
            f,
            "the replay differs at event {}:\n  recorded: {}\n  replayed: {}",
            self.index,
            show(&self.expected),
            show(&self.found)
        )
    }
}

/// Why a replay failed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ReplayError {
    /// The recording was made on other content.
    Content {
        /// What it was made on.
        recorded: ContentStamp,
        /// What it was given.
        given: ContentStamp,
    },
    /// The snapshot does not restore.
    Restore(RestoreError),
    /// The restored shard is not the recorded one (a bug in the snapshot or the restore).
    Snapshot,
    /// The restored shard refused to record itself.
    Record(RecordError),
    /// The replay did something else.
    Diverged(Divergence),
}

impl fmt::Display for ReplayError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Content { recorded, given } => write!(
                f,
                "the recording was made on other content: recorded {recorded:?}, given {given:?}"
            ),
            Self::Restore(error) => error.fmt(f),
            Self::Snapshot => f.write_str("the restored shard differs from the recorded snapshot"),
            Self::Record(error) => write!(f, "the replayed shard does not record: {error}"),
            Self::Diverged(divergence) => divergence.fmt(f),
        }
    }
}

impl std::error::Error for ReplayError {}

/// The recorded lines of the next [`crate::Inbound::Packets`].
#[derive(Debug, Default)]
struct RecordedLines(Vec<Box<str>>);

impl PacketQueues for RecordedLines {
    fn take(&mut self, _: SessionId, batch: &mut PacketBatch) {
        for line in self.0.drain(..) {
            batch.push(&line);
        }
    }
}

/// Replays `recording` on `content` with the systems of `registry` (the ones the recorded server ran) and checks
/// that the shard does exactly what was recorded.
///
/// # Errors
/// [`ReplayError`]; [`ReplayError::Diverged`] names the first event that differs.
pub fn replay(recording: &Recording, content: Arc<Content>, registry: Arc<Registry>) -> Result<Replayed, ReplayError> {
    let given = ContentStamp::of(&content);
    if given != recording.header.content {
        return Err(ReplayError::Content {
            recorded: recording.header.content,
            given,
        });
    }
    let header = &recording.header;
    let config = ShardConfig {
        index: header.shard,
        channels: header.channels.clone(),
        seed: header.seed,
        tick_ms: header.tick_ms,
    };
    let mut shard = Shard::restore(config, content, registry, &recording.snapshot).map_err(ReplayError::Restore)?;
    shard.start_recording().map_err(ReplayError::Record)?;
    if shard
        .state
        .recorder
        .as_ref()
        .is_none_or(|recorder| recorder.snapshot() != &recording.snapshot)
    {
        return Err(ReplayError::Snapshot);
    }

    let mut lines = RecordedLines::default();
    for event in &recording.events {
        match event {
            Event::Message {
                at,
                message,
                lines: recorded,
            } => {
                lines.0.clone_from(recorded);
                shard.handle(message.clone(), *at, &mut lines);
                lines.0.clear();
            }
            Event::Timers { at } => shard.run_due_timers(*at),
            Event::Ticks { at } => shard.tick_active_maps(*at),
            Event::Flush => shard.flush_output(&mut |_| {}),
            Event::Output { .. } => {}
            // The host took the shard's messages here; the next ones of the run find nothing left.
            Event::Outbound(_) => shard.drain_outbound().for_each(drop),
        }
    }
    // Messages the replay asked for and the recording never took show up as extra events. Output not flushed when
    // the recording stopped is not compared: the recorded host had not flushed it either.
    shard.drain_outbound().for_each(drop);
    let replayed = shard.stop_recording().ok_or(ReplayError::Snapshot)?;

    let compared = if recording.truncated {
        recording.events.len()
    } else {
        recording.events.len().max(replayed.events.len())
    };
    for index in 0..compared {
        let (expected, found) = (recording.events.get(index), replayed.events.get(index));
        if expected != found {
            return Err(ReplayError::Diverged(Divergence {
                index,
                expected: expected.map(event_text),
                found: found.map(event_text),
            }));
        }
    }
    let packets = replayed
        .events
        .iter()
        .filter(|event| matches!(event, Event::Output { .. }))
        .count();
    Ok(Replayed {
        events: compared,
        packets,
        recording: replayed,
    })
}
