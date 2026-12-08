//! A lobby on loopback ports for tests: the real listeners and flows, a storage backend of the test's choice, and a
//! world that records what it is handed ([`TestServer`]), or the real world's runtime on the synthetic content
//! ([`WorldServer`]).

use crate::client::{self, ChannelClient, ClientError, Granted, LoginAnswer};
use content::Content;
use game_api::Registry;
use ids::{AccountId, ChannelId};
use lobby::{
    ChannelConfig, ExitCompletion, InboundBatch, InboundReceiver, LinkId, Lobby, LobbyConfig, RunningLobby, Stopped,
    WorldEntry, WorldExit, WorldGate, WorldLink, WorldRefused,
};
use net::RateLimit;
use persistence::{
    AccountStatus, ClientPasswordDigest, CredentialHasher, HasherConfig, LoginName, NewAccount, Repositories, Role,
};
use proto::Region;
use runtime::{Runtime, RuntimeConfig};
use std::collections::BTreeMap;
use std::io;
use std::net::{Ipv4Addr, SocketAddr};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::task::{Wake, Waker};
use std::time::Duration;
use tokio::sync::Notify;

/// What the recording world was told, in order.
#[derive(Debug, Clone)]
pub enum WorldEvent {
    /// A character entered, answered with the link `entry.link`'s ID.
    Entered(Box<WorldEntry>, LinkId),
    /// A character's connection ended.
    Left(WorldExit),
}

/// A world that records every message and wakes whoever waits for one. It refuses entries while refusing is set;
/// it completes every exit at once unless told to hold them. The packet lines of each link stay queued until a test
/// reads them ([`RecordingWorld::lines`]), so a client that sends more than its limit floods.
#[derive(Debug, Default)]
pub struct RecordingWorld {
    events: Mutex<Vec<WorldEvent>>,
    /// The world's end of each link's inbound queue; kept after the exit, so a test reads the last lines.
    links: Mutex<BTreeMap<LinkId, InboundReceiver>>,
    /// For each link that left, whether its inbound queue was sealed when the world heard the exit.
    sealed_at_exit: Mutex<BTreeMap<LinkId, bool>>,
    /// Exits waiting for [`RecordingWorld::complete_exits`].
    held_exits: Mutex<Vec<ExitCompletion>>,
    refuse: AtomicBool,
    hold_exits: AtomicBool,
    next_link: AtomicU64,
    changed: Arc<Notify>,
    /// Characters whose saves the world says are not settled ([`WorldGate::is_unsettled`]).
    unsettled: Mutex<std::collections::BTreeSet<ids::CharacterId>>,
    /// Characters the world says head a family ([`WorldGate::is_family_head`]).
    heads: Mutex<std::collections::BTreeSet<ids::CharacterId>>,
    /// Characters the world says have bazaar listings ([`WorldGate::has_bazaar_listings`]).
    sellers: Mutex<std::collections::BTreeSet<ids::CharacterId>>,
}

/// Wakes the waiters of a [`RecordingWorld`] when lines arrive.
struct NotifyWake(Arc<Notify>);

impl Wake for NotifyWake {
    fn wake(self: Arc<Self>) {
        self.wake_by_ref();
    }

    fn wake_by_ref(self: &Arc<Self>) {
        self.0.notify_waiters();
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl RecordingWorld {
    /// Every message so far.
    #[must_use]
    pub fn events(&self) -> Vec<WorldEvent> {
        lock(&self.events).clone()
    }

    /// Makes the world say `character` heads a family (`true`) or not (`false`): its deletion is refused meanwhile.
    pub fn set_family_head(&self, character: ids::CharacterId, head: bool) {
        let mut set = lock(&self.heads);
        if head {
            set.insert(character);
        } else {
            set.remove(&character);
        }
    }

    /// Makes the world say `character` has bazaar listings (`true`) or none (`false`): its deletion is refused
    /// meanwhile.
    pub fn set_bazaar_seller(&self, character: ids::CharacterId, seller: bool) {
        let mut set = lock(&self.sellers);
        if seller {
            set.insert(character);
        } else {
            set.remove(&character);
        }
    }

    /// Makes the world say `character`'s saves are not settled (`true`) or are (`false`): its deletion waits meanwhile.
    pub fn set_unsettled(&self, character: ids::CharacterId, unsettled: bool) {
        let mut set = lock(&self.unsettled);
        if unsettled {
            set.insert(character);
        } else {
            set.remove(&character);
        }
    }

    /// Makes the world refuse (or take again) every entry.
    pub fn set_refusing(&self, refuse: bool) {
        self.refuse.store(refuse, Ordering::Relaxed);
    }

    /// Makes the world keep the completions of the exits from now on (`true`), as a world still saving, or complete
    /// them at once (`false`, the default).
    pub fn set_holding_exits(&self, hold: bool) {
        self.hold_exits.store(hold, Ordering::Relaxed);
    }

    /// Completes every exit held so far; returns how many.
    pub fn complete_exits(&self) -> usize {
        let held: Vec<_> = lock(&self.held_exits).drain(..).collect();
        let count = held.len();
        for done in held {
            done.complete();
        }
        count
    }

    /// Whether the link's inbound queue was sealed when the world heard its exit (`None` before the exit): the lines
    /// the connection accepted stay readable ([`RecordingWorld::lines`]).
    #[must_use]
    pub fn sealed_at_exit(&self, link: LinkId) -> Option<bool> {
        lock(&self.sealed_at_exit).get(&link).copied()
    }

    /// Takes the lines the link has queued so far, also the last ones of a link that left (empty for a link the
    /// world never took).
    #[must_use]
    pub fn lines(&self, link: LinkId) -> Vec<String> {
        let links = lock(&self.links);
        let Some(receiver) = links.get(&link) else {
            return Vec::new();
        };
        let mut batch = InboundBatch::new();
        receiver.drain(&mut batch);
        batch.lines().map(str::to_owned).collect()
    }

    /// Closes the link's inbound queue, as a world that drops the session: the connection ends at its next packet.
    pub fn close_link(&self, link: LinkId) {
        if let Some(receiver) = lock(&self.links).get(&link) {
            receiver.close();
        }
    }

    /// Waits until at least `count` lines of `link` arrived, at most `wait`; returns the lines taken (all of them,
    /// fewer on a timeout).
    pub async fn wait_for_lines(&self, link: LinkId, count: usize, wait: Duration) -> Vec<String> {
        let deadline = tokio::time::Instant::now() + wait;
        let mut taken = Vec::new();
        loop {
            let notified = self.changed.notified();
            let mut notified = std::pin::pin!(notified);
            notified.as_mut().enable();
            taken.extend(self.lines(link));
            if taken.len() >= count {
                return taken;
            }
            if tokio::time::timeout_at(deadline, notified).await.is_err() {
                taken.extend(self.lines(link));
                return taken;
            }
        }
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
        lock(&self.events).push(event);
        self.changed.notify_waiters();
    }
}

impl WorldGate for RecordingWorld {
    fn is_unsettled(&self, character: ids::CharacterId) -> bool {
        lock(&self.unsettled).contains(&character)
    }

    fn is_family_head(&self, character: ids::CharacterId) -> lobby::GateFuture<bool> {
        let head = lock(&self.heads).contains(&character);
        Box::pin(core::future::ready(head))
    }

    fn has_bazaar_listings(&self, character: ids::CharacterId) -> lobby::GateFuture<bool> {
        let seller = lock(&self.sellers).contains(&character);
        Box::pin(core::future::ready(seller))
    }

    fn enter(&self, entry: WorldEntry) -> Result<WorldLink, WorldRefused> {
        if self.refuse.load(Ordering::Relaxed) {
            return Err(WorldRefused);
        }
        let id = LinkId::new(self.next_link.fetch_add(1, Ordering::Relaxed) + 1);
        let wake = Waker::from(Arc::new(NotifyWake(Arc::clone(&self.changed))));
        let (link, receiver) = entry.link(id, wake);
        lock(&self.links).insert(id, receiver);
        self.record(WorldEvent::Entered(Box::new(entry), id));
        Ok(link)
    }

    /// The synthetic content's starting items and skills, as the server's world gives the content's (D77, D89).
    fn starting_items(&self, class: ids::Class) -> Result<lobby::StartingItems, &'static str> {
        static CONTENT: std::sync::OnceLock<Arc<Content>> = std::sync::OnceLock::new();
        let content = CONTENT.get_or_init(synthetic_content);
        let items = runtime::fixture::starting_items(content, class)?;
        let skills = runtime::fixture::starting_skills(content, class);
        Ok(lobby::StartingItems {
            items,
            skills,
            hold: None,
        })
    }

    fn leave(&self, exit: WorldExit, done: ExitCompletion) {
        let sealed = lock(&self.links)
            .get(&exit.link)
            .is_some_and(InboundReceiver::is_sealed);
        lock(&self.sealed_at_exit).insert(exit.link, sealed);
        // Kept (or completed) before the exit is recorded: a test that sees `Left` finds the completion held, or the
        // session done with.
        if self.hold_exits.load(Ordering::Relaxed) {
            lock(&self.held_exits).push(done);
        } else {
            done.complete();
        }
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

/// The synthetic content of the repository (`synthetic-content/`): every test of the world runs on it.
///
/// # Panics
/// When it does not load (a broken checkout).
#[must_use]
pub fn synthetic_content() -> Arc<Content> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../synthetic-content");
    Arc::new(content::load(&root).unwrap_or_else(|e| panic!("the synthetic content: {e}")))
}

/// The variable that names another full content folder than the repository's `data/` (`xtask::measure::FULL_CONTENT_ENV`).
pub const FULL_CONTENT_ENV: &str = "NOSVIBE_FULL_CONTENT";

/// The full game data: the folder [`FULL_CONTENT_ENV`] names when set and not empty, else the repository's `data/`
/// (`docs/spec/content/import.md` §0).
#[must_use]
pub fn full_content_dir() -> PathBuf {
    std::env::var_os(FULL_CONTENT_ENV)
        .filter(|dir| !dir.is_empty())
        .map_or_else(
            || Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data"),
            PathBuf::from,
        )
}

/// The full game data ([`full_content_dir`]), loaded.
///
/// # Panics
/// When it does not load.
#[must_use]
pub fn full_content() -> Arc<Content> {
    let root = full_content_dir();
    Arc::new(content::load(&root).unwrap_or_else(|e| panic!("the full content in {}: {e}", root.display())))
}

/// A lobby handing characters to the real world's runtime: shard threads, the save worker, the clock
/// (`docs/spec/world/saves.md`), on the synthetic content.
pub struct WorldServer {
    /// The lobby, with its storage.
    pub server: TestServer,
    /// The world.
    pub runtime: Runtime,
}

impl WorldServer {
    /// Starts the runtime with `world` and the systems of `registry`, saving to `repos`, then a lobby with `config`
    /// handing characters to it. Call it on a multi-threaded tokio runtime: the save worker runs there.
    ///
    /// # Errors
    /// The operating system's error when a port cannot be bound or a thread started.
    pub async fn start(
        config: LobbyConfig,
        repos: Repositories,
        registry: Arc<Registry>,
        world: &RuntimeConfig,
    ) -> io::Result<Self> {
        let runtime = Runtime::start(
            world,
            synthetic_content(),
            registry,
            &repos,
            tokio::runtime::Handle::current(),
        )
        .await
        .map_err(io::Error::other)?;
        let channels: Vec<ChannelId> = config.channels.iter().map(|channel| channel.id).collect();
        let server = TestServer::start_with_world(config, repos, Some(runtime.gate())).await?;
        runtime.publish_channels(
            channels
                .into_iter()
                .filter_map(|channel| Some((channel, server.lobby.channel_addr(channel)?))),
        );
        Ok(Self { server, runtime })
    }

    /// The runtime configuration for a lobby's channels: one shard per channel up to two, seed 1, the manual clock
    /// (time moves only when a test says so).
    #[must_use]
    pub fn world_config(lobby: &LobbyConfig) -> RuntimeConfig {
        let mut config = RuntimeConfig::new(lobby.channels.iter().map(|c| c.id).collect());
        config.seed = 1;
        config.clock = runtime::ClockMode::Manual;
        config
    }

    /// Signs `name` in (password `password`), enters `channel`, creates a character in slot 0 named `<name>Hero` when
    /// the account has none, and enters the world with it.
    ///
    /// # Errors
    /// [`ClientError`] when a step fails.
    pub async fn in_world(&self, name: &str, password: &str, channel: u8) -> Result<ChannelClient, ClientError> {
        let granted = self.server.login(name, password).await?.granted()?;
        let (mut client, list) = self.server.enter_with(&granted, name, password, channel).await?;
        if list.is_empty() {
            client.send(&format!("Char_NEW {name}Hero 0 0 0 0")).await?;
            client.character_list().await?;
        }
        client.enter_world(0).await?;
        Ok(client)
    }

    /// Stops the lobby (a second for the connections), then the world (five seconds), in the server's order.
    pub async fn stop(self) -> (Stopped, runtime::Stopped) {
        let lobby = self.server.stop().await;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(5);
        (lobby, self.runtime.shutdown(deadline).await)
    }
}
