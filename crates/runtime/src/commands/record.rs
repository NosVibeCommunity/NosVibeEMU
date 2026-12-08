//! `record.start` and `record.stop` (`docs/spec/toolkit/recorder.md`): the recorder runs inside each shard; the host
//! flushes the step before it starts, and writes the file when it stops.

use super::host::{host, spec};
use crate::host::ShardHost;
use crate::record::{Taken, Written};
use crate::runtime::{RuntimeError, Shared};
use control::{Availability, CommandsBuilder};
use game_api::{Access, Args, CommandError, Param, ParamKind, Role};
use ids::ChannelId;
use serde_json::{Value, json};
use std::sync::Arc;

const CHANNEL: Param = Param::optional("channel", ParamKind::Integer, "only the shard of this channel");

/// Adds `record.start` and `record.stop`, and the realm's `realm.record.start`, `realm.record.stop` and
/// `realm.status`.
pub(crate) fn register_record(shared: &Arc<Shared>, commands: &mut CommandsBuilder) {
    let access = Access {
        role: Role::Administrator,
        changes_state: true,
    };
    host(
        commands,
        shared,
        spec(
            "realm.record.start",
            &[],
            "Starts recording the realm coordinator (D153): its state now, then every message of its inbox with its \
             time and what it did after it, until realm.record.stop. A recording that runs is replaced.",
            &[],
            access,
            Availability::Always,
        ),
        realm_record_start,
    );
    host(
        commands,
        shared,
        spec(
            "realm.record.stop",
            &[],
            "Stops the realm's recording and writes it to a file in the recordings folder (`realm-<time>.nvrealm`); \
             `scenario replay` replays it.",
            &[],
            access,
            Availability::Always,
        ),
        realm_record_stop,
    );
    host(
        commands,
        shared,
        spec(
            "realm.status",
            &["realm"],
            "The realm coordinator: characters in its directory, operations reserved and made final, its counters, \
             the requests its full inbox refused, whether it records.",
            &[],
            Access {
                role: Role::GameMaster,
                changes_state: false,
            },
            Availability::Always,
        ),
        realm_status,
    );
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

/// What a shard's part of `record.stop` started.
enum Stopping {
    /// No recording ran and none waited.
    Nothing,
    /// An earlier stop's recording is still being written: nothing was taken.
    Writing,
    /// The recording is being written; the outcome comes on `outcome`.
    Started {
        events: usize,
        truncated: bool,
        outcome: tokio::sync::oneshot::Receiver<Written>,
    },
}

impl ShardHost {
    /// Flushes the step and starts the shard's recording, unless a stopped one is being written or waits.
    pub(crate) fn start_recording(&mut self) -> Value {
        let slot = Arc::clone(&self.recording_slot);
        let started = slot.start_when_free(|| {
            self.flush_step();
            self.shard.start_recording()
        });
        match started {
            Ok(Ok(())) => {
                tracing::info!(shard = self.index, "recording started");
                json!({
                    "shard": self.index,
                    "recording": true,
                    "at_ms": self.shard.now().as_millis(),
                    "players": self.shard.world().player_count(),
                })
            }
            Ok(Err(error)) => json!({ "shard": self.index, "recording": false, "refused": error.to_string() }),
            Err(refused) => json!({ "shard": self.index, "recording": false, "refused": refused }),
        }
    }

    /// Takes the recording to write (one whose file could not be written before, else the running one, stopped) and
    /// starts its write off the shard thread; the slot stays reserved until the write ends, whatever becomes of the
    /// command.
    fn stop_recording(&mut self) -> Stopping {
        match self.recording_slot.take(|| self.shard.stop_recording()) {
            Taken::Nothing => Stopping::Nothing,
            Taken::Writing => Stopping::Writing,
            Taken::Recording(recording) => {
                let (events, truncated) = (recording.events.len(), recording.truncated);
                let outcome = self
                    .recording_slot
                    .write(self.recordings.clone(), recording, self.writer);
                Stopping::Started {
                    events,
                    truncated,
                    outcome,
                }
            }
        }
    }
}

/// Starts each shard's recording; answers each shard's outcome, a shard that is busy or gone included, and goes on.
async fn record_start(shared: Arc<Shared>, args: String) -> Result<Value, CommandError> {
    let mut answers = Vec::new();
    for shard in shards(&shared, &args)? {
        answers.push(match shared.hub.ask(shard, ShardHost::start_recording).await {
            Ok(answer) => answer,
            Err(error) => json!({ "shard": shard, "recording": false, "error": unavailable(error).to_string() }),
        });
    }
    Ok(Value::Array(answers))
}

/// Stops each shard's recording and writes it; answers each shard's outcome. A shard whose file cannot be written
/// keeps its recording for the next `record.stop`, and the others go on.
async fn record_stop(shared: Arc<Shared>, args: String) -> Result<Value, CommandError> {
    let mut answers = Vec::new();
    for shard in shards(&shared, &args)? {
        let stopping = match shared.hub.ask(shard, ShardHost::stop_recording).await {
            Ok(stopping) => stopping,
            Err(error) => {
                answers.push(json!({ "shard": shard, "error": unavailable(error).to_string() }));
                continue;
            }
        };
        answers.push(match stopping {
            Stopping::Nothing => json!({ "shard": shard, "recording": false }),
            Stopping::Writing => json!({
                "shard": shard,
                "error": "an earlier record.stop's recording is still being written; try again",
            }),
            Stopping::Started {
                events,
                truncated,
                outcome,
            } => written(shard, events, truncated, outcome.await.ok()),
        });
    }
    Ok(Value::Array(answers))
}

/// A shard's answer once its write ended. `None`: the writer could not be started (the recording is kept).
fn written(shard: usize, events: usize, truncated: bool, outcome: Option<Written>) -> Value {
    match outcome {
        Some(Written::File(path)) => {
            tracing::info!(shard, path = %path.display(), events, truncated, "recording written");
            json!({
                "shard": shard,
                "file": path.display().to_string(),
                "events": events,
                "truncated": truncated,
            })
        }
        Some(Written::Kept(error)) => {
            tracing::error!(shard, %error, "a recording could not be written; kept for the next record.stop");
            json!({
                "shard": shard,
                "error": format!("the recording could not be written: {error}"),
                "events": events,
                "kept": true,
            })
        }
        None => {
            tracing::error!(
                shard,
                "a recording could not be written: no writer; kept for the next record.stop"
            );
            json!({
                "shard": shard,
                "error": "the recording could not be written: no writer could be started",
                "events": events,
                "kept": true,
            })
        }
    }
}

async fn realm_record_start(shared: Arc<Shared>, _: String) -> Result<Value, CommandError> {
    shared.hub.realm.record(true).await;
    Ok(json!({ "recording": true }))
}

async fn realm_record_stop(shared: Arc<Shared>, _: String) -> Result<Value, CommandError> {
    let Some(recording) = shared.hub.realm.record(false).await else {
        return Err(CommandError::Refused("the realm is not recording"));
    };
    let dir = shared.recordings.clone();
    let written = tokio::task::spawn_blocking(move || crate::record::write_realm(&dir, &recording))
        .await
        .map_err(|_| CommandError::Refused("the recording's write failed"))?;
    match written {
        Ok(path) => Ok(json!({ "file": path.display().to_string() })),
        Err(error) => {
            tracing::error!(%error, "the realm's recording could not be written: it is lost");
            Err(CommandError::Refused("the realm's recording could not be written"))
        }
    }
}

async fn realm_status(shared: Arc<Shared>, _: String) -> Result<Value, CommandError> {
    let view = shared
        .hub
        .realm
        .inspect()
        .await
        .ok_or(CommandError::Refused("the realm is gone"))?;
    Ok(json!({
        "online": view.online,
        "reservations": view.reservations,
        "finalized": view.finalized,
        "messages": view.stats.messages,
        "deliveries": view.stats.deliveries,
        "reserved": view.stats.reserved,
        "refused": view.stats.refused,
        "faults": view.stats.faults,
        "inbox_refused": shared.hub.realm.refused(),
        "recording": view.recording,
    }))
}
