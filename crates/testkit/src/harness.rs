//! A lobby on loopback ports for tests: the real listeners and flows, a storage backend of the test's choice, and a
//! world that records what it is handed.

use crate::client::{self, ChannelClient, ClientError, Granted, LoginAnswer};
use ids::{AccountId, ChannelId};
use lobby::{ChannelConfig, Lobby, LobbyConfig, RunningLobby, Stopped, WorldEntry, WorldExit, WorldGate, WorldRefused};
use net::RateLimit;
use persistence::{
    AccountStatus, ClientPasswordDigest, CredentialHasher, HasherConfig, LoginName, NewAccount, Repositories, Role,
};
use proto::Region;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;
use tokio::sync::Notify;

/// What the recording world was told, in order.
#[derive(Debug, Clone)]
pub enum WorldEvent {
    /// A character entered.
    Entered(Box<WorldEntry>),
    /// A character's connection ended.
    Left(WorldExit),
}

/// A world that records every message and wakes whoever waits for one. It refuses entries while `refuse` is set.
#[derive(Debug, Default)]
pub struct RecordingWorld {
    events: Mutex<Vec<WorldEvent>>,
    refuse: std::sync::atomic::AtomicBool,
    changed: Notify,
}

impl RecordingWorld {
    /// Every message so far.
    #[must_use]
    pub fn events(&self) -> Vec<WorldEvent> {
        self.events.lock().unwrap_or_else(PoisonError::into_inner).clone()
    }

    /// Makes the world refuse (or take again) every entry.
    pub fn set_refusing(&self, refuse: bool) {
        self.refuse.store(refuse, std::sync::atomic::Ordering::Relaxed);
    }

    /// Waits until at least `count` messages arrived, at most `wait`; returns them.
    pub async fn wait_for(&self, count: usize, wait: Duration) -> Vec<WorldEvent> {
        let deadline = tokio::time::Instant::now() + wait;
        loop {
            // Registered before the check: `record` wakes only waiters already registered (`notify_waiters`), so an
            // event between the check and the wait would otherwise be missed until the timeout.
            let notified = self.changed.notified();
            let mut notified = std::pin::pin!(notified);
            notified.as_mut().enable();
            let events = self.events();
            if events.len() >= count {
                return events;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                return self.events();
            }
        }
    }

    fn record(&self, event: WorldEvent) {
        self.events.lock().unwrap_or_else(PoisonError::into_inner).push(event);
        self.changed.notify_waiters();
    }
}

impl WorldGate for RecordingWorld {
    fn enter(&self, entry: WorldEntry) -> Result<(), WorldRefused> {
        if self.refuse.load(std::sync::atomic::Ordering::Relaxed) {
            return Err(WorldRefused);
        }
        self.record(WorldEvent::Entered(Box::new(entry)));
        Ok(())
    }

    fn leave(&self, exit: WorldExit) {
        self.record(WorldEvent::Left(exit));
    }
}

/// The configuration of a test server: a login and two channels on free loopback ports, generous limits (tests
/// open many connections at once), short timeouts. Tests change what they check.
#[must_use]
pub fn test_config() -> LobbyConfig {
    let loopback = SocketAddr::from((Ipv4Addr::LOCALHOST, 0));
    let channels = (1..=2)
        .map(|n| ChannelConfig {
            id: ChannelId::new(n),
            bind: loopback,
            public_address: Ipv4Addr::LOCALHOST,
            capacity: 100,
        })
        .collect();
    let mut config = LobbyConfig::new(loopback, "Test Server", channels);
    let generous = RateLimit {
        burst: 1000,
        refill: Duration::from_millis(1),
    };
    config.limits.connections_per_address = 1000;
    config.limits.connection_rate = generous;
    config.limits.login_attempts = generous;
    config.timeouts.login = Duration::from_secs(5);
    config.timeouts.handshake = Duration::from_secs(5);
    config.timeouts.idle = Duration::from_secs(30);
    config
}

/// A running lobby with its storage and world.
pub struct TestServer {
    /// The lobby.
    pub lobby: RunningLobby,
    /// Its storage.
    pub repos: Repositories,
    /// Its world.
    pub world: Arc<RecordingWorld>,
    /// The hasher it checks passwords with.
    pub hasher: CredentialHasher,
}

impl TestServer {
    /// Starts a lobby with `config` on `repos`.
    ///
    /// # Errors
    /// The operating system's error when a port cannot be bound.
    pub async fn start(config: LobbyConfig, repos: Repositories) -> io::Result<Self> {
        Self::start_with_world(config, repos, None).await
    }

    /// Starts a lobby with `config` on `repos`, handing characters to `gate` instead of the recording world when one
    /// is given (the recording world then records nothing).
    ///
    /// # Errors
    /// The operating system's error when a port cannot be bound.
    pub async fn start_with_world(
        config: LobbyConfig,
        repos: Repositories,
        gate: Option<Arc<dyn WorldGate>>,
    ) -> io::Result<Self> {
        let hasher = test_hasher();
        let world = Arc::new(RecordingWorld::default());
        let gate = gate.unwrap_or_else(|| Arc::clone(&world) as Arc<dyn WorldGate>);
        let lobby = Lobby::start(config, repos.clone(), hasher.clone(), gate).await?;
        Ok(Self {
            lobby,
            repos,
            world,
            hasher,
        })
    }

    /// The login's address.
    #[must_use]
    pub fn login_addr(&self) -> SocketAddr {
        self.lobby.login_addr()
    }

    /// A channel's address.
    ///
    /// # Panics
    /// When the channel does not exist (a mistake in the test).
    #[must_use]
    pub fn channel_addr(&self, channel: u8) -> SocketAddr {
        self.lobby
            .channel_addr(ChannelId::new(channel))
            .unwrap_or_else(|| panic!("no channel {channel}"))
    }

    /// Creates an account with `password`, `role` and `status`.
    ///
    /// # Panics
    /// When the account cannot be created (a mistake in the test or a broken backend).
    pub async fn account_with(&self, name: &str, password: &str, role: Role, status: AccountStatus) -> AccountId {
        let credential = self
            .hasher
            .hash(&ClientPasswordDigest::from_password(password))
            .await
            .unwrap_or_else(|e| panic!("hashing: {e}"));
        let login = LoginName::new(name).unwrap_or_else(|e| panic!("login name {name}: {e}"));
        self.repos
            .accounts
            .create_account(NewAccount {
                login,
                credential,
                role,
                status,
            })
            .await
            .unwrap_or_else(|e| panic!("creating {name}: {e}"))
            .id
    }

    /// Creates an active player account.
    pub async fn account(&self, name: &str, password: &str) -> AccountId {
        self.account_with(name, password, Role::Player, AccountStatus::Active)
            .await
    }

    /// Signs in with `NoS0575` (no client version).
    ///
    /// # Errors
    /// [`ClientError`] when the login connection fails.
    pub async fn login(&self, name: &str, password: &str) -> Result<LoginAnswer, ClientError> {
        client::login(self.login_addr(), &client::password_login(name, password, None)).await
    }

    /// Signs in with `NoS0575`, enters channel 1 and reads the character list.
    ///
    /// # Errors
    /// [`ClientError`] when a step fails.
    pub async fn enter(&self, name: &str, password: &str) -> Result<(ChannelClient, Vec<String>), ClientError> {
        let granted = self.login(name, password).await?.granted()?;
        self.enter_with(&granted, name, password, 1).await
    }

    /// Enters `channel` with a server list already received, and reads the character list.
    ///
    /// # Errors
    /// [`ClientError`] when a step fails.
    pub async fn enter_with(
        &self,
        granted: &Granted,
        name: &str,
        password: &str,
        channel: u8,
    ) -> Result<(ChannelClient, Vec<String>), ClientError> {
        let mut client =
            ChannelClient::connect(self.channel_addr(channel), granted.key, name, password, granted.region).await?;
        let list = client.character_list().await?;
        Ok((client, list))
    }

    /// Stops the lobby, giving connections a second to end (cancelling those still running after three quarters).
    pub async fn stop(self) -> Stopped {
        self.lobby.stop(Duration::from_secs(1)).await
    }
}

/// A hasher with the cheapest parameters: tests check behaviour, not cost.
///
/// # Panics
/// Never: the parameters are valid.
#[must_use]
pub fn test_hasher() -> CredentialHasher {
    CredentialHasher::new(HasherConfig::INSECURE_FAST).unwrap_or_else(|e| panic!("test hasher: {e}"))
}

/// The region of an English client.
pub const ENGLISH: Region = Region::English;
