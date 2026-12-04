//! [`Lobby`]: binds the login and channel ports and runs the flows on every connection.

use crate::channel;
use crate::config::{ChannelConfig, LobbyConfig};
use crate::login;
use crate::sessions::{SessionBounds, Sessions};
use crate::world::WorldGate;
use ids::{AccountId, ChannelId};
use net::{Admission, Listener, ListenerContext, RateLimiter, Shutdown};
use persistence::{CredentialHasher, Repositories};
use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::task::JoinHandle;
use tokio::time::Instant;

/// What the flows share: configuration, storage, the session registry and the limits.
pub(crate) struct Shared {
    pub(crate) config: LobbyConfig,
    /// The server name as the server list writes it (`^` for spaces).
    pub(crate) server_name: String,
    /// Each channel with the address it is actually bound to.
    pub(crate) channels: Vec<BoundChannel>,
    pub(crate) repos: Repositories,
    pub(crate) hasher: CredentialHasher,
    pub(crate) world: Arc<dyn WorldGate>,
    pub(crate) sessions: Arc<Sessions>,
    pub(crate) login_attempts: RateLimiter,
    pub(crate) maintenance: AtomicBool,
    /// When each account may create a character again.
    pub(crate) creation_cooldowns: Mutex<HashMap<AccountId, Instant>>,
}

/// A channel and the address it listens on.
#[derive(Debug, Clone)]
pub(crate) struct BoundChannel {
    pub(crate) config: ChannelConfig,
    pub(crate) port: u16,
    /// The public address as text, for the server list.
    pub(crate) address: String,
}

impl Shared {
    pub(crate) fn in_maintenance(&self) -> bool {
        self.maintenance.load(Ordering::Relaxed)
    }

    /// The time left of the account's creation cooldown at `now`, if any.
    pub(crate) fn creation_cooldown(&self, account: AccountId, now: Instant) -> Option<Duration> {
        let cooldowns = self.creation_cooldowns.lock().unwrap_or_else(PoisonError::into_inner);
        cooldowns
            .get(&account)
            .map(|until| until.saturating_duration_since(now))
            .filter(|left| !left.is_zero())
    }

    /// Starts the account's creation cooldown at `now`, before the insert: a creation whose answer is lost (the
    /// client left, the deadline passed) may still have been stored, so the cooldown stays unless
    /// [`Shared::cancel_creation_cooldown`] is called for a creation that was certainly refused.
    pub(crate) fn start_creation_cooldown(&self, account: AccountId, now: Instant) {
        let mut cooldowns = self.creation_cooldowns.lock().unwrap_or_else(PoisonError::into_inner);
        // Forget the ones that are over, so the map holds only accounts that created recently.
        cooldowns.retain(|_, until| *until > now);
        if let Some(until) = now.checked_add(self.config.creation_cooldown) {
            cooldowns.insert(account, until);
        }
    }

    /// Drops the account's cooldown again: the creation that started it was refused and stored nothing (taken name or
    /// slot). Only called when the account had no cooldown before (the creation checks that first).
    pub(crate) fn cancel_creation_cooldown(&self, account: AccountId) {
        let mut cooldowns = self.creation_cooldowns.lock().unwrap_or_else(PoisonError::into_inner);
        cooldowns.remove(&account);
    }
}

/// The lobby of a server: everything before the world.
pub struct Lobby;

/// A running lobby: its addresses, its sessions, and the way to stop it.
pub struct RunningLobby {
    shared: Arc<Shared>,
    shutdown: Shutdown,
    listeners: Vec<JoinHandle<()>>,
    login_addr: SocketAddr,
    /// The watch that forgets leaving sessions at their bound ([`Sessions::expire_leaving`]); stopped with the lobby.
    leaving: AbortOnDrop,
}

/// A task aborted when it is dropped.
struct AbortOnDrop(JoinHandle<()>);

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        self.0.abort();
    }
}

impl Lobby {
    /// Binds the login and every channel, and starts accepting.
    ///
    /// # Errors
    /// The operating system's error when a port cannot be bound.
    pub async fn start(
        config: LobbyConfig,
        repos: Repositories,
        hasher: CredentialHasher,
        world: Arc<dyn WorldGate>,
    ) -> io::Result<RunningLobby> {
        let sessions = Arc::new(Self::sessions(&config));
        Self::start_with_sessions(config, repos, hasher, world, sessions).await
    }

    /// The session registry a lobby with `config` runs on: made apart when something outside the lobby needs it before
    /// the lobby starts ([`Sessions::hold_account`] for the server's fixtures).
    #[must_use]
    pub fn sessions(config: &LobbyConfig) -> Sessions {
        Sessions::with_bounds(SessionBounds {
            leave: config.timeouts.leave,
            move_ticket: config.session_key_lifetime,
        })
    }

    /// [`Lobby::start`] on `sessions` (made with [`Lobby::sessions`]).
    ///
    /// # Errors
    /// The operating system's error when a port cannot be bound.
    pub async fn start_with_sessions(
        config: LobbyConfig,
        repos: Repositories,
        hasher: CredentialHasher,
        world: Arc<dyn WorldGate>,
        sessions: Arc<Sessions>,
    ) -> io::Result<RunningLobby> {
        let login_listener = Listener::bind(config.login).await?;
        let login_addr = login_listener.local_addr()?;
        let mut channel_listeners = Vec::with_capacity(config.channels.len());
        let mut channels = Vec::with_capacity(config.channels.len());
        for channel in &config.channels {
            let listener = Listener::bind(channel.bind).await?;
            channels.push(BoundChannel {
                config: channel.clone(),
                port: listener.local_addr()?.port(),
                address: channel.public_address.to_string(),
            });
            channel_listeners.push((channel.id, listener));
        }
        let limits = config.limits;
        let shutdown = Shutdown::new();
        let context = ListenerContext {
            settings: limits.connection,
            admission: Arc::new(Admission::new(limits.connections_per_address, limits.connection_rate)),
            shutdown: shutdown.signal(),
        };
        let shared = Arc::new(Shared {
            server_name: config.server_name.replace(' ', "^"),
            maintenance: AtomicBool::new(config.maintenance),
            login_attempts: RateLimiter::new(limits.login_attempts),
            channels,
            repos,
            hasher,
            world,
            sessions,
            creation_cooldowns: Mutex::new(HashMap::new()),
            config,
        });

        let mut listeners = Vec::with_capacity(channel_listeners.len() + 1);
        let login_shared = Arc::clone(&shared);
        listeners.push(login_listener.serve_login(
            context.clone(),
            Arc::new(move |connection| Box::pin(login::serve(Arc::clone(&login_shared), connection))),
        ));
        for (id, listener) in channel_listeners {
            let channel_shared = Arc::clone(&shared);
            listeners.push(listener.serve_channel(
                context.clone(),
                Arc::new(move |connection| Box::pin(channel::serve(Arc::clone(&channel_shared), id, connection))),
            ));
        }
        let sessions = Arc::clone(&shared.sessions);
        let leaving = AbortOnDrop(tokio::spawn(async move { sessions.expire_leaving().await }));
        tracing::info!(login = %login_addr, channels = shared.channels.len(), "lobby started");
        Ok(RunningLobby {
            shared,
            shutdown,
            listeners,
            login_addr,
            leaving,
        })
    }
}

impl RunningLobby {
    /// The address the login listens on.
    #[must_use]
    pub fn login_addr(&self) -> SocketAddr {
        self.login_addr
    }

    /// The address a channel listens on (its public address and bound port).
    #[must_use]
    pub fn channel_addr(&self, id: ChannelId) -> Option<SocketAddr> {
        self.shared
            .channels
            .iter()
            .find(|c| c.config.id == id)
            .map(|c| SocketAddr::new(c.config.public_address.into(), c.port))
    }

    /// The session registry (shared: it outlives [`RunningLobby::stop`], so a caller can check it afterwards).
    #[must_use]
    pub fn sessions(&self) -> &Arc<Sessions> {
        &self.shared.sessions
    }

    /// Turns maintenance on or off: while on, only trial game masters and above sign in, enter a channel or select a
    /// character.
    pub fn set_maintenance(&self, on: bool) {
        self.shared.maintenance.store(on, Ordering::Relaxed);
    }

    /// Stops accepting, ends every connection (sessions in the world leave it), and gives the connections `grace` to
    /// finish. Three quarters of it they get to end on their own; then every connection still running is cancelled
    /// where it waits (a query, a password hash, a write), which ends its session and tells the world as a normal end
    /// does, and the rest of `grace` is for that.
    pub async fn stop(self, grace: Duration) -> Stopped {
        self.shutdown.start();
        for listener in self.listeners {
            let _ = listener.await;
        }
        let own_time = grace.saturating_mul(3) / 4;
        let stopped = if self.shutdown.drained(own_time).await {
            Stopped::Drained
        } else {
            let cancelled = self.shutdown.running();
            self.shutdown.cancel();
            if self.shutdown.drained(grace.saturating_sub(own_time)).await {
                Stopped::Cancelled(cancelled)
            } else {
                Stopped::Stuck(self.shutdown.running())
            }
        };
        drop(self.leaving);
        tracing::info!(?stopped, "lobby stopped");
        stopped
    }
}

/// How the connections ended when the lobby stopped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stopped {
    /// Every connection ended on its own.
    Drained,
    /// This many were still running after their time and were cancelled; all have ended.
    Cancelled(usize),
    /// This many had not ended even after the cancellation (a task blocking its thread): the process should exit
    /// anyway.
    Stuck(usize),
}
