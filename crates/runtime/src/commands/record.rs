//! `record.start` and `record.stop` (`docs/spec/toolkit/recorder.md`): the recorder runs inside each shard; the host
//! flushes the step before it starts, and writes the file when it stops.

use super::host::{host, spec};
use crate::host::ShardHost;
use crate::runtime::{RuntimeError, Shared};
use control::{Availability, CommandsBuilder};
use game_api::{Access, Args, CommandError, Param, ParamKind, Role};
use ids::ChannelId;
use serde_json::{Value, json};
use shard::Recording;
use std::sync::Arc;

const CHANNEL: Param = Param::optional("channel", ParamKind::Integer, "only the shard of this channel");

/// Adds `record.start` and `record.stop`.
pub(crate) fn register_record(shared: &Arc<Shared>, commands: &mut CommandsBuilder) {
    let access = Access {
        role: Role::Administrator,
        changes_state: true,
    };
    host(
        commands,
        shared,
        spec(
            "record.start",
            &[],
            "Starts recording every shard (or the shard of `channel`) at its inbox: a snapshot of the shard, then \
             every message with its time and every packet it sends, until record.stop. A shard already recording, or \
             with system timers pending, refuses.",
            const { &[CHANNEL] },
            access,
            Availability::Always,
        ),
        record_start,
    );
    host(
        commands,
        shared,
        spec(
            "record.stop",
            &[],
            "Stops the recordings of every shard (or the shard of `channel`) and writes each to a file in the \
             recordings folder; answers each shard's file, or why it could not be written (the recording is then \
             kept, and the next record.stop retries it). `scenario replay` replays a file in the simulator.",
            const { &[CHANNEL] },
            access,
            Availability::Always,
        ),
        record_stop,
    );
}

const USAGE: &str = "record.start|record.stop [<channel>]";

/// The shards a call names: the one of `channel`, or every one.
fn shards(shared: &Shared, args: &str) -> Result<Vec<usize>, CommandError> {
    let channel = Args::new(args)
        .number::<u8>("channel")
        .map_err(|_| CommandError::Usage(USAGE))?;
    match channel {
        Some(channel) => shared
            .hub
            .shard_of(ChannelId::new(channel))
            .map(|shard| vec![shard])
            .ok_or(CommandError::NotFound("channel")),
        None => Ok((0..shared.hub.shards.len()).collect()),
    }
}

fn unavailable(error: RuntimeError) -> CommandError {
    match error {
        RuntimeError::Busy => CommandError::Refused("a shard is busy; try again"),
        _ => CommandError::Refused("a shard is gone"),
    }
}

impl ShardHost {
    /// Flushes the step and starts the shard's recording.
    fn start_recording(&mut self) -> Value {
        if self.unwritten.is_some() {
            return json!({
                "shard": self.index,
                "recording": false,
                "refused": "a stopped recording waits to be written; record.stop retries it",
            });
        }
        self.flush_step();
        match self.shard.start_recording() {
            Ok(()) => {
                tracing::info!(shard = self.index, "recording started");
                json!({
                    "shard": self.index,
                    "recording": true,
                    "at_ms": self.shard.now().as_millis(),
                    "players": self.shard.world().player_count(),
                })
            }
            Err(error) => json!({ "shard": self.index, "recording": false, "refused": error.to_string() }),
        }
    }

    /// The recording to write: one whose file could not be written before, else the running one, stopped.
    fn take_recording(&mut self) -> Option<Recording> {
        self.unwritten.take().or_else(|| self.shard.stop_recording())
    }
}

async fn record_start(shared: Arc<Shared>, args: String) -> Result<Value, CommandError> {
    let mut answers = Vec::new();
    for shard in shards(&shared, &args)? {
        answers.push(
            shared
                .hub
                .ask(shard, ShardHost::start_recording)
                .await
                .map_err(unavailable)?,
        );
    }
    Ok(Value::Array(answers))
}

/// Stops each shard's recording and writes it; answers each shard's outcome. A shard whose file cannot be written
/// keeps its recording for the next `record.stop`, and the others go on.
async fn record_stop(shared: Arc<Shared>, args: String) -> Result<Value, CommandError> {
    let mut answers = Vec::new();
    for shard in shards(&shared, &args)? {
        let recording = match shared.hub.ask(shard, ShardHost::take_recording).await {
            Ok(recording) => recording,
            Err(error) => {
                answers.push(json!({ "shard": shard, "error": unavailable(error).to_string() }));
                continue;
            }
        };
        let Some(recording) = recording else {
            answers.push(json!({ "shard": shard, "recording": false }));
            continue;
        };
        answers.push(write_or_keep(&shared, shard, recording).await);
    }
    Ok(Value::Array(answers))
}

/// Writes `recording` off the shard thread; when that fails, gives it back to its shard for a retry.
async fn write_or_keep(shared: &Arc<Shared>, shard: usize, recording: Recording) -> Value {
    let (events, truncated) = (recording.events.len(), recording.truncated);
    let dir = shared.recordings.clone();
    let written = tokio::task::spawn_blocking(move || {
        let written = crate::record::write(&dir, &recording);
        (written, recording)
    })
    .await;
    let (error, recording) = match written {
        Ok((Ok(path), _)) => {
            tracing::info!(shard, path = %path.display(), events, truncated, "recording written");
            return json!({
                "shard": shard,
                "file": path.display().to_string(),
                "events": events,
                "truncated": truncated,
            });
        }
        Ok((Err(error), recording)) => (error.to_string(), recording),
        // The writer panicked: the recording went with it.
        Err(_) => {
            tracing::error!(shard, "writing a recording panicked; the recording is lost");
            return json!({ "shard": shard, "error": "writing the recording panicked; it is lost", "kept": false });
        }
    };
    let kept = shared
        .hub
        .ask(shard, move |host| host.unwritten = Some(recording))
        .await
        .is_ok();
    tracing::error!(shard, %error, kept, "a recording could not be written");
    json!({
        "shard": shard,
        "error": format!("the recording could not be written: {error}"),
        "events": events,
        "kept": kept,
    })
}
