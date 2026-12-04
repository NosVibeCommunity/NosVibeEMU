//! [`Runtime`]: starts the shard threads and the save worker, and stops them in order.

use crate::clock::Clock;
use crate::config::{ClockMode, RuntimeConfig};
use crate::host::{Envelope, ShardHost, ShardView};
use crate::hub::{Admission, Gate, Hub, ShardLink, ShardState};
use crate::saves::{AnswerSink, SaveWorker};
use content::Content;
use game_api::{CommandError, Registry};
use ids::ChannelId;
use lobby::WorldGate;
use persistence::Repositories;
use shard::{CommandCaller, Inbound, Shard, ShardConfig, assign_channels};
use std::collections::HashMap;
use std::fmt;
use std::net::SocketAddr;
use std::sync::mpsc;
use std::sync::{Arc, Mutex, PoisonError};
use std::thread::JoinHandle;
use tokio::sync::oneshot;
use tokio::time::Instant;
use world::GameTime;

/// The highest port `mz` can name: the client keeps it as a signed 16-bit number.
const MOVE_PORT_MAX: u16 = 32767;

/// The world's host: one thread per shard, the save worker, the clock (`docs/spec/world/saves.md`).
#[derive(Debug)]
pub struct Runtime {
    hub: Arc<Hub>,
    clock: Arc<Clock>,
    /// Held while the manual clock moves and its wakes are queued: two advances at once queue their wakes in the
    /// same order on every shard.
    advancing: Mutex<()>,
    threads: Vec<JoinHandle<()>>,
}

/// The runtime could not do what was asked.
#[derive(Debug)]
pub enum RuntimeError {
    /// No shard owns the channel.
    NoSuchChannel(ChannelId),
    /// The shard stopped or failed and answers nothing more.
    ShardGone,
    /// The shard's inbox holds as many commands, inspections, entries and clock wakes as it admits: try again later.
    Busy,
    /// The clock is real: only a manual clock is advanced.
    RealClock,
    /// The operating system did not start a shard thread.
    Spawn(std::io::Error),
}

impl fmt::Display for RuntimeError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NoSuchChannel(channel) => write!(f, "no shard owns channel {channel}"),
            Self::ShardGone => f.write_str("the shard is gone"),
            Self::Busy => f.write_str("the shard is busy"),
            Self::RealClock => f.write_str("the clock is real and cannot be advanced"),
            Self::Spawn(error) => write!(f, "starting a shard thread: {error}"),
        }
    }
}

impl std::error::Error for RuntimeError {}

/// How the stop went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Stopped {
    /// Shards that did not confirm the stop (every character out, final saves handed over) by the deadline.
    pub shards_late: usize,
    /// Whether every save was written (or given up) by the deadline.
    pub saves_drained: bool,
    /// Shard threads that had not ended by the deadline (left running; the process ends anyway).
    pub threads_stuck: usize,
}

impl Runtime {
    /// Starts one thread per shard, the save worker on `tokio`, and the clock, with the systems of `registry` on
    /// `content`, saving to `repos`.
    ///
    /// # Errors
    /// [`RuntimeError::Spawn`] when a thread cannot be started.
    pub fn start(
        config: &RuntimeConfig,
        content: Arc<Content>,
        registry: Arc<Registry>,
        repos: &Repositories,
        tokio: tokio::runtime::Handle,
    ) -> Result<Self, RuntimeError> {
        let assigned = assign_channels(&config.channels, config.shards);
        let mut inboxes = Vec::with_capacity(assigned.len());
        let mut senders = Vec::with_capacity(assigned.len());
        let mut shard_of = HashMap::new();
        for (index, channels) in assigned.iter().enumerate() {
            for &channel in channels {
                shard_of.insert(channel, index);
            }
            let (sender, inbox) = mpsc::channel();
            senders.push(sender);
            inboxes.push(inbox);
        }
        let answers = senders.clone();
        let sink: AnswerSink = Arc::new(move |answer| {
            if let Some(inbox) = answers.get(answer.shard) {
                let _ = inbox.send(Envelope::Saved(answer));
            }
        });
        let saves = SaveWorker::new(Arc::clone(&repos.characters), config.saves, tokio, sink);
        let links = senders
            .into_iter()
            .map(|sender| ShardLink::new(sender, config.inbox_limit.max(1)))
            .collect();
        let hub = Arc::new(Hub::new(links, shard_of, saves));
        let clock = Arc::new(Clock::new(config.clock));

        let mut threads = Vec::with_capacity(assigned.len());
        for ((index, channels), inbox) in assigned.into_iter().enumerate().zip(inboxes) {
            let shard_config = ShardConfig {
                index: u16::try_from(index).unwrap_or(u16::MAX),
                channels,
                seed: config.seed,
                tick_ms: config.tick_ms,
            };
            let shard = Shard::new(shard_config, Arc::clone(&content), Arc::clone(&registry));
            let host = ShardHost::new(index, shard, inbox, Arc::clone(&clock), Arc::clone(&hub));
            let spawned = std::thread::Builder::new()
                .name(format!("shard-{index}"))
                .spawn(move || host.run());
            match spawned {
                Ok(thread) => threads.push(thread),
                Err(error) => {
                    // The threads already started hold the hub that holds their inboxes: end them.
                    for shard in 0..hub.shards.len() {
                        let _ = hub.send(shard, Envelope::Halt);
                    }
                    return Err(RuntimeError::Spawn(error));
                }
            }
        }
        tracing::info!(shards = threads.len(), seed = config.seed, clock = ?config.clock, "world started");
        Ok(Self {
            hub,
            clock,
            advancing: Mutex::new(()),
            threads,
        })
    }

    /// Tells the world where each channel takes clients (the lobby's public address and bound port of each), for the
    /// `mz` of a channel move (`docs/spec/world/channels.md` §2). Call it once the lobby listens. A move to a channel
    /// with no address published, or one that is not IPv4, is refused. A port above `32767` is published with a
    /// warning: the real client reads the port as a signed 16-bit number (`packets::channel::ChannelMove`) and cannot
    /// reach it, so a server for it configures lower ports (tests bind free ports and use their own client).
    pub fn publish_channels(&self, channels: impl IntoIterator<Item = (ChannelId, SocketAddr)>) {
        for (channel, address) in channels {
            let SocketAddr::V4(address) = address else {
                tracing::warn!(%channel, %address, "the channel's address is not IPv4: moves there are refused");
                continue;
            };
            if address.port() > MOVE_PORT_MAX {
                tracing::warn!(%channel, %address,
                    "the channel's port is above 32767: the client cannot follow a channel move there");
            }
            self.hub.publish(channel, address);
        }
    }

    /// The lobby's way into the world.
    #[must_use]
    pub fn gate(&self) -> Arc<dyn WorldGate> {
        Arc::new(Gate(Arc::clone(&self.hub)))
    }

    /// The clock's time now.
    #[must_use]
    pub fn now(&self) -> GameTime {
        self.clock.now()
    }

    /// Moves a manual clock `ms` forward and wakes every shard, which runs what became due; returns the new time.
    /// Advances from several threads are serialized with their wakes, so every shard sees the wakes in the order of
    /// their times.
    ///
    /// A wake counts against a shard's inbox bound like a command: while a shard is stalled, advances fill its place
    /// and are then refused, before the clock moves, so a caller cannot queue wakes without bound.
    ///
    /// # Errors
    /// [`RuntimeError::RealClock`]; [`RuntimeError::Busy`] when a running shard has no room (the clock did not move).
    pub fn advance_clock(&self, ms: u64) -> Result<GameTime, RuntimeError> {
        if self.clock.mode() != ClockMode::Manual {
            return Err(RuntimeError::RealClock);
        }
        // Nothing panics while holding the lock.
        let _advancing = self.advancing.lock().unwrap_or_else(PoisonError::into_inner);
        let links = &self.hub.shards;
        // An ended thread takes nothing more: it neither needs the wake nor holds the clock back.
        let woken = |link: &ShardLink| link.state() != ShardState::Ended;
        for (index, link) in links.iter().enumerate() {
            if woken(link) && !link.admit() {
                for admitted in links.iter().take(index).filter(|link| woken(link)) {
                    admitted.release_place();
                }
                return Err(RuntimeError::Busy);
            }
        }
        let now = self.clock.advance(ms).ok_or(RuntimeError::RealClock)?;
        for link in links.iter().filter(|link| woken(link)) {
            if link.inbox.send(Envelope::Wake(now)).is_err() {
                link.release_place();
            }
        }
        Ok(now)
    }

    /// The clock's mode.
    #[must_use]
    pub fn clock_mode(&self) -> ClockMode {
        self.clock.mode()
    }

    /// What the shard of `channel` holds.
    ///
    /// # Errors
    /// [`RuntimeError::NoSuchChannel`], [`RuntimeError::ShardGone`], [`RuntimeError::Busy`].
    pub async fn inspect(&self, channel: ChannelId) -> Result<ShardView, RuntimeError> {
        let shard = self.hub.shard_of(channel).ok_or(RuntimeError::NoSuchChannel(channel))?;
        let (reply, answer) = oneshot::channel();
        self.hub
            .send_admitted(shard, Envelope::Inspect(reply))
            .map_err(admission_error)?;
        answer.await.map_err(|_| RuntimeError::ShardGone)
    }

    /// Runs a command on the shard of `channel` (the front ends of task 2.10 call this).
    ///
    /// # Errors
    /// [`RuntimeError::NoSuchChannel`], [`RuntimeError::ShardGone`], [`RuntimeError::Busy`]; the command's own error
    /// inside.
    pub async fn command(
        &self,
        channel: ChannelId,
        name: &str,
        args: &str,
        caller: CommandCaller,
    ) -> Result<Result<String, CommandError>, RuntimeError> {
        let shard = self.hub.shard_of(channel).ok_or(RuntimeError::NoSuchChannel(channel))?;
        let (reply, answer) = oneshot::channel();
        let envelope = Envelope::Command {
            name: name.into(),
            args: args.into(),
            caller,
            reply,
        };
        self.hub.send_admitted(shard, envelope).map_err(admission_error)?;
        answer.await.map_err(|_| RuntimeError::ShardGone)
    }

    /// Whether no save is being written or waits.
    #[must_use]
    pub fn saves_idle(&self) -> bool {
        self.hub.saves.is_idle()
    }

    /// Stops the world by `deadline` (`docs/spec/connection/sessions.md` §7): every shard lets its characters go with
    /// a final save, the save worker writes what it holds, then the shard threads end. Call it after the lobby
    /// stopped (its connections' exits are then already in the shards' inboxes) and before the database closes.
    pub async fn shutdown(mut self, deadline: Instant) -> Stopped {
        for shard in 0..self.hub.shards.len() {
            let _ = self.hub.send(shard, Envelope::Message(Inbound::Shutdown));
        }
        let shards_late = self.wait_for_shards(ShardState::Stopped, deadline).await;
        let saves_drained = self.hub.saves.drained(deadline).await;
        for shard in 0..self.hub.shards.len() {
            let _ = self.hub.send(shard, Envelope::Halt);
        }
        let threads_stuck = self.wait_for_shards(ShardState::Ended, deadline).await;
        for thread in std::mem::take(&mut self.threads) {
            if thread.is_finished() {
                let _ = thread.join();
            }
        }
        let stopped = Stopped {
            shards_late,
            saves_drained,
            threads_stuck,
        };
        tracing::info!(?stopped, "world stopped");
        stopped
    }

    /// Waits until every shard reached `state` (a poisoned shard counts as stopped), at most until `deadline`;
    /// returns how many did not.
    async fn wait_for_shards(&self, state: ShardState, deadline: Instant) -> usize {
        loop {
            let notified = self.hub.changed.notified();
            let mut notified = std::pin::pin!(notified);
            notified.as_mut().enable();
            let behind = self.hub.shards.iter().filter(|link| link.state() < state).count();
            if behind == 0 {
                return 0;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return self.hub.shards.iter().filter(|link| link.state() < state).count();
            }
        }
    }
}

/// The error of a message from the outside that the shard did not take.
fn admission_error(refused: Admission) -> RuntimeError {
    match refused {
        Admission::Full => RuntimeError::Busy,
        Admission::Gone => RuntimeError::ShardGone,
    }
}

impl Drop for Runtime {
    /// A runtime dropped without [`Runtime::shutdown`] (a test that ends early) still ends its threads: they hold the
    /// hub that holds their inboxes, so they would otherwise wait for ever.
    fn drop(&mut self) {
        for shard in 0..self.hub.shards.len() {
            let _ = self.hub.send(shard, Envelope::Halt);
        }
    }
}
