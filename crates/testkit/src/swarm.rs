//! The swarm (plan §10.2, `docs/spec/toolkit/budgets.md`, "The swarm"): N headless bots on a live server, for
//! latency and memory measurements.
//!
//! Each bot signs in with an existing account (password login), enters a channel, creates a character in slot 0 when
//! the account has none (a new character starts on the content's start map, so a swarm of new accounts stands on one
//! map), and enters the world. It then reads everything the server sends (a bot that stops reading would be
//! disconnected for a full output queue) and, while the swarm acts, does what its [`Behaviour`] says at a fixed period.
//!
//! The behaviour is pluggable: [`Idle`] does nothing; [`Walker`] walks between two cells; [`Patrol`] walks a closed
//! ring of cells, each bot from its own place on it. The movement system checks every walk and shows an accepted one
//! to the rest of the map (`mv`).
//!
//! The phases are the caller's: [`Swarm::enter`] (every bot on its map, with the time each took), then
//! [`Swarm::act`] for a while, then [`Swarm::leave`]. Between them a measurement reads the server (`memory`,
//! `metrics`).

use crate::client::{self, ChannelClient, ClientError};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use telemetry::Histogram;
use tokio::sync::watch;
use tokio::task::JoinHandle;
use tokio::time::Instant;

/// What a bot does at each step of [`Swarm::act`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    /// Nothing this time.
    Nothing,
    /// Walk to a cell at a speed (`walk`, with the client's check value).
    Walk {
        /// Column.
        x: u16,
        /// Row.
        y: u16,
        /// The speed announced.
        speed: u8,
    },
    /// Send a packet line as it is.
    Line(String),
}

/// What the bots of a swarm do while it acts: the action of bot `bot` at its `step`-th step (from 0).
pub trait Behaviour: Send + Sync {
    /// The action.
    fn action(&self, bot: usize, step: u64) -> Action;
}

/// Bots that stand still.
#[derive(Clone, Copy, Debug, Default)]
pub struct Idle;

impl Behaviour for Idle {
    fn action(&self, _: usize, _: u64) -> Action {
        Action::Nothing
    }
}

/// Bots that walk back and forth between two cells, one walk per step.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Walker {
    /// One end.
    pub a: (u16, u16),
    /// The other end.
    pub b: (u16, u16),
    /// The speed the bots announce (their class's base speed).
    pub speed: u8,
}

impl Behaviour for Walker {
    fn action(&self, _: usize, step: u64) -> Action {
        let (x, y) = if step.is_multiple_of(2) { self.b } else { self.a };
        Action::Walk {
            x,
            y,
            speed: self.speed,
        }
    }
}

/// Bots that walk a closed ring of cells, one cell of it per step, bot `n` starting `n` cells along it: the bots of
/// a map walk different cells at once, each walk short enough to be accepted (a ring's neighbours, and its first cell
/// from where the bots stand, within the tolerance of `docs/spec/world/movement.md` §2.4).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Patrol {
    /// The ring's cells, in order; the last leads back to the first.
    pub ring: Vec<(u16, u16)>,
    /// The speed the bots announce (their class's base speed).
    pub speed: u8,
}

impl Patrol {
    /// A ring around the middle of the synthetic town, (8, 5) to (12, 7): clear of its pillars, each cell at most two
    /// cells from the next and four from the start point (12, 6), where new characters and the bots' fixtures stand.
    #[must_use]
    pub fn town(speed: u8) -> Self {
        Self {
            ring: vec![(9, 5), (11, 5), (12, 6), (11, 7), (9, 7), (8, 6)],
            speed,
        }
    }
}

impl Behaviour for Patrol {
    fn action(&self, bot: usize, step: u64) -> Action {
        if self.ring.is_empty() {
            return Action::Nothing;
        }
        let len = self.ring.len() as u64;
        let at = (bot as u64 % len + step % len) % len;
        let (x, y) = self.ring[usize::try_from(at).unwrap_or(0)];
        Action::Walk {
            x,
            y,
            speed: self.speed,
        }
    }
}

/// How a swarm logs in.
#[derive(Clone, Debug)]
pub struct SwarmConfig {
    /// The server's login address.
    pub login: SocketAddr,
    /// The bots' accounts, in order (they exist; their password is `password`).
    pub accounts: Vec<String>,
    /// Their password.
    pub password: String,
    /// The channel to enter (its number in the server list).
    pub channel: u8,
    /// The wait between two bots' starts (a ramp that spares the login's rate limits).
    pub ramp: Duration,
    /// How long one bot may take from its login to its map: the whole entry (login, channel, character list and
    /// creation, map); a bot still entering then fails with [`ClientError::TimedOut`].
    pub enter_timeout: Duration,
}

/// Why a bot did not enter.
#[derive(Debug)]
pub struct BotFailed {
    /// The bot's number.
    pub bot: usize,
    /// What went wrong.
    pub error: ClientError,
}

/// What the swarm's bots read and did.
#[derive(Debug, Default)]
struct Counters {
    received: AtomicU64,
    moves: AtomicU64,
    teleports: AtomicU64,
    portals: AtomicU64,
    actions: AtomicU64,
    lost: AtomicU64,
}

/// What a swarm measured so far.
#[derive(Clone, Debug)]
pub struct SwarmReport {
    /// Bots in the world.
    pub bots: usize,
    /// From each bot's login to its map (`c_map`).
    pub enter: Histogram,
    /// Packets the bots received.
    pub received: u64,
    /// Of those, the `mv`s: another player's accepted walk (a refused one is a `tp`).
    pub moves: u64,
    /// Of those, the `tp`s: a refused walk puts its walker back, seen by the walker and its map.
    pub teleports: u64,
    /// Of those, the `gp`s: the portals drawn, at the map join and again when a content reload changes the map's
    /// portals (`docs/spec/content/reload.md` §5).
    pub portals: u64,
    /// Actions the bots took.
    pub actions: u64,
    /// Bots whose connection ended while in the world.
    pub lost: u64,
}

/// How long a bot reads at most before it looks at the phase again.
const PHASE_CHECK: Duration = Duration::from_millis(100);

/// The phase every bot follows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Stand,
    Act,
    Leave,
}

/// Bots in the world (see the module documentation).
pub struct Swarm {
    phase: watch::Sender<Phase>,
    behaviour: watch::Sender<Arc<dyn Behaviour>>,
    period: watch::Sender<Duration>,
    bots: Vec<JoinHandle<()>>,
    counters: Arc<Counters>,
    enter: Histogram,
}

impl std::fmt::Debug for Swarm {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Swarm")
            .field("bots", &self.bots.len())
            .finish_non_exhaustive()
    }
}

/// One bot from its login to its map, within [`SwarmConfig::enter_timeout`] as a whole (a server that accepts and
/// never answers must not hold a bot longer); its client and the time it took.
async fn enter_one(config: &SwarmConfig, account: &str) -> Result<(ChannelClient, Duration), ClientError> {
    let started = Instant::now();
    let deadline = started + config.enter_timeout;
    let client = tokio::time::timeout_at(deadline, enter_steps(config, account, deadline))
        .await
        .map_err(|_| ClientError::TimedOut)??;
    Ok((client, started.elapsed()))
}

/// One bot of `config` signed in as `account` and on its map, its client handed over (a measurement that drives one
/// client itself: `durable_answer_ms`).
///
/// # Errors
/// [`ClientError`] when a step fails or takes longer than the configuration's entry timeout.
pub async fn enter_bot(config: &SwarmConfig, account: &str) -> Result<ChannelClient, ClientError> {
    enter_one(config, account).await.map(|(client, _)| client)
}

/// The steps of [`enter_one`]; the map's wait ends by `deadline`.
async fn enter_steps(config: &SwarmConfig, account: &str, deadline: Instant) -> Result<ChannelClient, ClientError> {
    let line = client::password_login(account, &config.password, None);
    let granted = client::login(config.login, &line).await?.granted()?;
    let listed = granted
        .channels
        .iter()
        .find(|listed| listed.channel == config.channel)
        .ok_or_else(|| ClientError::Unexpected(format!("no channel {} in {}", config.channel, granted.line)))?;
    let addr = SocketAddr::new(config.login.ip(), listed.port);
    let mut client = ChannelClient::connect(addr, granted.key, account, &config.password, granted.region).await?;
    if client.character_list().await?.is_empty() {
        let name: String = account.chars().filter(char::is_ascii_alphanumeric).take(10).collect();
        client.send(&format!("Char_NEW {name}B 0 0 0 0")).await?;
        client.character_list().await?;
    }
    client.enter_world(0).await?;
    client
        .wait_for("c_map", deadline.saturating_duration_since(Instant::now()))
        .await?;
    Ok(client)
}

impl Swarm {
    /// Signs every bot in and puts it on its map, one start per `ramp`; returns when every bot is in the world or
    /// failed. The bots stand still until [`Swarm::act`].
    pub async fn enter(config: &SwarmConfig) -> (Self, Vec<BotFailed>) {
        let (phase, _) = watch::channel(Phase::Stand);
        let (behaviour, _) = watch::channel::<Arc<dyn Behaviour>>(Arc::new(Idle));
        let (period, _) = watch::channel(Duration::from_millis(500));
        let counters = Arc::new(Counters::default());
        let mut entering = Vec::with_capacity(config.accounts.len());
        for (bot, account) in config.accounts.iter().enumerate() {
            let (bot_config, account) = (config.clone(), account.clone());
            entering.push(tokio::spawn(
                async move { (bot, enter_one(&bot_config, &account).await) },
            ));
            tokio::time::sleep(config.ramp).await;
        }
        let mut swarm = Self {
            phase,
            behaviour,
            period,
            bots: Vec::new(),
            counters,
            enter: Histogram::new(),
        };
        let mut failed = Vec::new();
        for task in entering {
            let Ok((bot, entered)) = task.await else {
                continue;
            };
            match entered {
                Ok((client, took)) => {
                    swarm.enter.record(took);
                    let task = swarm.run_bot(bot, client);
                    swarm.bots.push(task);
                }
                Err(error) => failed.push(BotFailed { bot, error }),
            }
        }
        (swarm, failed)
    }

    fn run_bot(&self, bot: usize, mut client: ChannelClient) -> JoinHandle<()> {
        let phase = self.phase.subscribe();
        let behaviour = self.behaviour.subscribe();
        let period = self.period.subscribe();
        let counters = Arc::clone(&self.counters);
        tokio::spawn(async move {
            let mut step = 0u64;
            // Bots act out of phase with each other: spread over the period by their number.
            let mut next = None;
            loop {
                let now = *phase.borrow();
                if now == Phase::Leave {
                    break;
                }
                let wait = match (now, next) {
                    (Phase::Act, Some(at)) => at,
                    (Phase::Act, None) => {
                        let every = *period.borrow();
                        let offset = every.mul_f64((bot % 97) as f64 / 97.0);
                        let at = Instant::now() + offset;
                        next = Some(at);
                        at
                    }
                    _ => {
                        next = None;
                        step = 0;
                        Instant::now() + Duration::from_millis(200)
                    }
                };
                // At most a tenth of a second per read, so a change of phase is seen soon (no `select!`: tokio's
                // macros are not in the tree).
                let slice = wait.saturating_duration_since(Instant::now()).min(PHASE_CHECK);
                match client.recv_within(slice).await {
                    Ok(line) => {
                        counters.received.fetch_add(1, Ordering::Relaxed);
                        let counted = match line.split(' ').next() {
                            Some("mv") => Some(&counters.moves),
                            Some("tp") => Some(&counters.teleports),
                            Some("gp") => Some(&counters.portals),
                            _ => None,
                        };
                        if let Some(counter) = counted {
                            counter.fetch_add(1, Ordering::Relaxed);
                        }
                        continue;
                    }
                    Err(ClientError::TimedOut) => {}
                    Err(_) => {
                        counters.lost.fetch_add(1, Ordering::Relaxed);
                        return;
                    }
                }
                if now != Phase::Act || Instant::now() < wait {
                    continue;
                }
                let action = behaviour.borrow().action(bot, step);
                let sent = match action {
                    Action::Nothing => Ok(()),
                    Action::Walk { x, y, speed } => client.walk(x, y, speed).await,
                    Action::Line(line) => client.send(&line).await,
                };
                if sent.is_err() {
                    counters.lost.fetch_add(1, Ordering::Relaxed);
                    return;
                }
                counters.actions.fetch_add(1, Ordering::Relaxed);
                step += 1;
                next = Some(wait + *period.borrow());
            }
            client.close().await;
        })
    }

    /// How many bots are in the world.
    #[must_use]
    pub fn len(&self) -> usize {
        self.bots.len()
    }

    /// Whether no bot entered.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.bots.is_empty()
    }

    /// Lets the bots act as `behaviour` says, one action per `period` each, for `duration`; they stand still again
    /// after it.
    pub async fn act(&self, behaviour: Arc<dyn Behaviour>, period: Duration, duration: Duration) {
        self.behaviour.send_replace(behaviour);
        self.period.send_replace(period);
        self.phase.send_replace(Phase::Act);
        tokio::time::sleep(duration).await;
        self.phase.send_replace(Phase::Stand);
    }

    /// What the swarm measured so far.
    #[must_use]
    pub fn report(&self) -> SwarmReport {
        SwarmReport {
            bots: self.bots.len(),
            enter: self.enter.clone(),
            received: self.counters.received.load(Ordering::Relaxed),
            moves: self.counters.moves.load(Ordering::Relaxed),
            teleports: self.counters.teleports.load(Ordering::Relaxed),
            portals: self.counters.portals.load(Ordering::Relaxed),
            actions: self.counters.actions.load(Ordering::Relaxed),
            lost: self.counters.lost.load(Ordering::Relaxed),
        }
    }

    /// Every bot closes its connection; returns once they all did.
    pub async fn leave(self) -> SwarmReport {
        let report = self.report();
        self.phase.send_replace(Phase::Leave);
        for bot in self.bots {
            let _ = bot.await;
        }
        report
    }
}
