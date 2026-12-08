//! [`replay`]: runs a [`Recording`] on a shard restored from its snapshot and checks, event by event, that it does
//! what the recorded shard did (`docs/spec/toolkit/recorder.md`, "Replay").
//!
//! The restored shard records itself while it replays; the two recordings must be equal. Messages are fed at their
//! recorded times, timers, ticks and reconcile work run where the host ran them, the output is flushed where the host
//! flushed it and the shard's messages are taken where the host took them, so even the grouping of the output is the
//! recorded one. A content commit is replayed by preparing its recorded change set against the version the replayed
//! shard runs on (`content::prepare`) and committing the result there, once its number and digest are the recorded
//! ones: one content folder replays any number of reloads and rollbacks (D46).

use super::{ContentStamp, Event, Recording, RestoreError, event_text};
use crate::config::ShardConfig;
use crate::message::{Commit, Inbound, PacketBatch, PacketQueues};
use crate::record::RecordError;
use crate::shard::Shard;
use content::{Content, ContentVersion, Refused};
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
    /// A recorded change set does not apply to the version the replayed shard runs on.
    ChangeRefused {
        /// The content event's index in the events.
        index: usize,
        /// Why `content::prepare_recorded` refused it.
        refused: Refused,
    },
    /// A recorded change set gives another version than the recorded one (another build's digest, or versions not
    /// committed one after the other).
    ChangeDiffers {
        /// The content event's index in the events.
        index: usize,
        /// The recorded version and digest.
        recorded: (ContentVersion, u64),
        /// What the change set gives here.
        prepared: (ContentVersion, u64),
    },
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
            Self::ChangeRefused { index, refused } => {
                write!(f, "the content change of event {index} does not apply: {refused}")
            }
            Self::ChangeDiffers {
                index,
                recorded: (version, digest),
                prepared: (got, got_digest),
            } => write!(
                f,
                "the content change of event {index} gives version {got} (digest {got_digest:016x}), not the recorded \
                 version {version} (digest {digest:016x})"
            ),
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

/// The commit of a recorded change set, prepared against `current` as the live host prepared it, once it gives the
/// recorded version and digest. A recording does not say which change was a rollback, so each is prepared with the
/// rollback rule, the recorded version as its target (`content::prepare_recorded`): a rollback that brought back its
/// target's slot gaps replays, and the digest proves the result is the recorded version (review of PR #11).
fn prepare_commit(
    current: &Content,
    changes: &content::ChangeSet,
    index: usize,
    recorded: (ContentVersion, u64),
) -> Result<Commit, ReplayError> {
    let prepared = content::prepare_recorded(current, changes.clone())
        .map_err(|refused| ReplayError::ChangeRefused { index, refused })?;
    let got = (prepared.content().version(), prepared.content().digest());
    if got != recorded {
        return Err(ReplayError::ChangeDiffers {
            index,
            recorded,
            prepared: got,
        });
    }
    let (content, diff, _) = prepared.into_parts();
    Ok(Commit {
        content: Arc::new(content),
        diff: Arc::new(diff),
    })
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
        wall_start_us: header.wall_start_us,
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
    for (index, event) in recording.events.iter().enumerate() {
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
            Event::Content {
                at,
                version,
                digest,
                changes,
            } => {
                let commit = prepare_commit(shard.content(), changes, index, (*version, *digest))?;
                shard.handle(Inbound::Commit(commit), *at, &mut lines);
            }
            Event::Reconciles { at } => shard.run_reconciles(*at),
            Event::Timers { at } => shard.run_due_timers(*at),
            Event::Ticks { at } => shard.tick_active_maps(*at),
            Event::Flush => shard.flush_output(&mut |_| {}),
            Event::Take => shard.drain_outbound().for_each(drop),
            Event::Output { .. } | Event::Outbound(_) => {}
        }
    }
    // Every flush and take is a recorded boundary, so what the replay sends or asks for at one the recorded shard
    // left empty is an extra event there. Output and messages pending after the last boundary are not compared: the
    // recorded host had not flushed or taken them either.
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
