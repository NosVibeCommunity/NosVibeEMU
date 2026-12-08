//! Connections that end the hard way: storage that never answers, a world that panics, the shutdown cancelling work
//! in progress (`docs/spec/connection/sessions.md` §3 and §7, `docs/spec/characters/selection.md` §1). The session
//! must end every time, or the account could never sign in again (`failc 4`). Memory backend only: the storage is a
//! stand-in that stalls on purpose.

use crate::support::{CLOSE_WAIT, info, on_memory, texts};
use ids::{AccountId, CharacterId, CharacterSlot};
use lobby::{ExitCompletion, LinkId, Stopped, WorldEntry, WorldExit, WorldGate, WorldLink, WorldRefused};
use packets::login::LoginRefusal;
use persistence::{
    Account, AccountRepository, Ban, BanRecord, Character, CharacterAccount, CharacterRepository, CharacterSnapshot,
    CreateAccountError, CreateCharacterError, LauncherCodeDigest, LoginName, NewAccount, NewBan, NewCharacter,
    NewLauncherToken, ReplaceAccount, ReplaceCharactersError, Replaced, RepoFuture, Repositories, Role,
    SaveCharacterError, Timestamp,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::task::Waker;
use std::time::Duration;
use testkit::client::{ChannelClient, LoginAnswer};
use testkit::harness::{TestServer, test_config};

#[test]
fn a_slow_account_lookup_cannot_outlast_the_login() {
    on_memory(a_slow_account_lookup_cannot_outlast_the_login_on);
}

#[test]
fn a_slow_ban_lookup_cannot_outlast_the_handshake() {
    on_memory(a_slow_ban_lookup_cannot_outlast_the_handshake_on);
}

#[test]
fn the_shutdown_cancels_a_stalled_login() {
    on_memory(the_shutdown_cancels_a_stalled_login_on);
}

#[test]
fn the_shutdown_ends_a_stalled_character_screen_and_its_session() {
    on_memory(the_shutdown_ends_a_stalled_character_screen_and_its_session_on);
}

#[test]
fn a_stalled_screen_query_releases_the_session_when_the_client_leaves() {
    on_memory(a_stalled_screen_query_releases_the_session_when_the_client_leaves_on);
}

#[test]
fn a_stalled_screen_query_releases_the_session_at_its_deadline() {
    on_memory(a_stalled_screen_query_releases_the_session_at_its_deadline_on);
}

#[test]
fn a_stalled_cross_channel_slot_lookup_releases_the_session_when_the_client_leaves() {
    on_memory(a_stalled_cross_channel_slot_lookup_releases_the_session_when_the_client_leaves_on);
}

#[test]
fn a_creation_stored_without_a_reply_still_starts_the_cooldown() {
    on_memory(a_creation_stored_without_a_reply_still_starts_the_cooldown_on);
}

#[test]
fn a_world_that_panics_on_entry_does_not_keep_the_session() {
    on_memory(a_world_that_panics_on_entry_does_not_keep_the_session_on);
}

#[test]
fn a_world_that_panics_on_exit_does_not_keep_the_session() {
    on_memory(a_world_that_panics_on_exit_does_not_keep_the_session_on);
}

/// Storage that answers as `inner` does, except that the calls switched on never answer.
struct Stalling {
    inner: Repositories,
    logins: AtomicBool,
    bans: AtomicBool,
    lists: AtomicBool,
    slots: AtomicBool,
    creations: AtomicBool,
    /// Creations are stored, then their answer never comes (the insert committed, the reply was lost).
    stored_creations: AtomicBool,
    /// Creations wait for a permit of `writes`, then are stored even when their caller is gone (a database that
    /// commits a transaction its client stopped waiting for).
    held_creations: AtomicBool,
    writes: Arc<tokio::sync::Semaphore>,
    deletions: AtomicBool,
    /// How many calls have stalled so far.
    stalled: AtomicUsize,
}

impl Stalling {
    /// A call that never answers, counted.
    fn never<'a, T: Send + 'a, E: Send + 'a>(&self) -> RepoFuture<'a, T, E> {
        self.stalled.fetch_add(1, Ordering::Relaxed);
        Box::pin(std::future::pending())
    }

    fn stalled(&self) -> usize {
        self.stalled.load(Ordering::Relaxed)
    }
}

impl Stalling {
    fn over(inner: Repositories) -> Arc<Self> {
        Arc::new(Self {
            inner,
            logins: AtomicBool::new(false),
            bans: AtomicBool::new(false),
            lists: AtomicBool::new(false),
            slots: AtomicBool::new(false),
            creations: AtomicBool::new(false),
            stored_creations: AtomicBool::new(false),
            held_creations: AtomicBool::new(false),
            writes: Arc::new(tokio::sync::Semaphore::new(0)),
            deletions: AtomicBool::new(false),
            stalled: AtomicUsize::new(0),
        })
    }

    fn repositories(self: &Arc<Self>) -> Repositories {
        Repositories {
            accounts: Arc::clone(self) as Arc<dyn AccountRepository>,
            characters: Arc::clone(self) as Arc<dyn CharacterRepository>,
            items: Arc::clone(&self.inner.items),
            realm: Arc::clone(&self.inner.realm),
        }
    }
}

impl AccountRepository for Stalling {
    fn create_account(&self, account: NewAccount) -> RepoFuture<'_, Account, CreateAccountError> {
        self.inner.accounts.create_account(account)
    }

    fn find_by_login<'a>(&'a self, login: &'a LoginName) -> RepoFuture<'a, Option<Account>> {
        if self.logins.load(Ordering::Relaxed) {
            return self.never();
        }
        self.inner.accounts.find_by_login(login)
    }

    fn find_by_id(&self, id: AccountId) -> RepoFuture<'_, Option<Account>> {
        self.inner.accounts.find_by_id(id)
    }

    fn add_ban(&self, ban: NewBan) -> RepoFuture<'_, ()> {
        self.inner.accounts.add_ban(ban)
    }

    fn active_ban(&self, account: AccountId, now: Timestamp) -> RepoFuture<'_, Option<Ban>> {
        if self.bans.load(Ordering::Relaxed) {
            return self.never();
        }
        self.inner.accounts.active_ban(account, now)
    }

    fn lift_bans<'a>(&'a self, account: AccountId, reason: &'a str, now: Timestamp) -> RepoFuture<'a, u64> {
        self.inner.accounts.lift_bans(account, reason, now)
    }

    fn bans(&self, account: AccountId) -> RepoFuture<'_, Vec<BanRecord>> {
        self.inner.accounts.bans(account)
    }

    fn set_role(&self, account: AccountId, role: Role) -> RepoFuture<'_, ()> {
        self.inner.accounts.set_role(account, role)
    }

    fn account_of_character<'a>(&'a self, name: &'a str) -> RepoFuture<'a, Option<CharacterAccount>> {
        self.inner.accounts.account_of_character(name)
    }

    fn issue_launcher_token(&self, token: NewLauncherToken) -> RepoFuture<'_, ()> {
        self.inner.accounts.issue_launcher_token(token)
    }

    fn redeem_launcher_token<'a>(
        &'a self,
        code: &'a LauncherCodeDigest,
        now: Timestamp,
        accept_until: Timestamp,
    ) -> RepoFuture<'a, Option<AccountId>> {
        self.inner.accounts.redeem_launcher_token(code, now, accept_until)
    }
}

impl CharacterRepository for Stalling {
    fn list_characters(&self, account: AccountId) -> RepoFuture<'_, Vec<Character>> {
        if self.lists.load(Ordering::Relaxed) {
            return self.never();
        }
        self.inner.characters.list_characters(account)
    }

    fn character_in_slot(&self, account: AccountId, slot: CharacterSlot) -> RepoFuture<'_, Option<Character>> {
        if self.slots.load(Ordering::Relaxed) {
            return self.never();
        }
        self.inner.characters.character_in_slot(account, slot)
    }

    fn create_character(&self, character: NewCharacter) -> RepoFuture<'_, Character, CreateCharacterError> {
        if self.creations.load(Ordering::Relaxed) {
            return self.never();
        }
        if self.stored_creations.load(Ordering::Relaxed) {
            self.stalled.fetch_add(1, Ordering::Relaxed);
            let stored = self.inner.characters.create_character(character);
            return Box::pin(async move {
                let _ = stored.await;
                std::future::pending().await
            });
        }
        if self.held_creations.load(Ordering::Relaxed) {
            self.stalled.fetch_add(1, Ordering::Relaxed);
            let characters = Arc::clone(&self.inner.characters);
            let writes = Arc::clone(&self.writes);
            let write = tokio::spawn(async move {
                writes.acquire().await.unwrap().forget();
                characters.create_character(character).await
            });
            return Box::pin(async move { write.await.unwrap() });
        }
        self.inner.characters.create_character(character)
    }

    fn delete_character(
        &self,
        account: AccountId,
        slot: CharacterSlot,
        now: Timestamp,
    ) -> RepoFuture<'_, Option<CharacterId>> {
        if self.deletions.load(Ordering::Relaxed) {
            return self.never();
        }
        self.inner.characters.delete_character(account, slot, now)
    }

    fn save_character(&self, snapshot: CharacterSnapshot, version: u64) -> RepoFuture<'_, (), SaveCharacterError> {
        self.inner.characters.save_character(snapshot, version)
    }

    fn save_characters(&self, parts: [(CharacterSnapshot, u64); 2]) -> RepoFuture<'_, (), persistence::SaveJointError> {
        self.inner.characters.save_characters(parts)
    }

    fn save_character_with(
        &self,
        snapshot: CharacterSnapshot,
        version: u64,
        write: persistence::RealmWrite,
    ) -> RepoFuture<'_, (), SaveCharacterError> {
        self.inner.characters.save_character_with(snapshot, version, write)
    }

    fn replace_characters(
        &self,
        account: ReplaceAccount,
        characters: Vec<NewCharacter>,
        save_version: u64,
        now: Timestamp,
    ) -> RepoFuture<'_, Replaced, ReplaceCharactersError> {
        self.inner
            .characters
            .replace_characters(account, characters, save_version, now)
    }

    fn count_on_maps<'a>(&'a self, maps: &'a [ids::MapId]) -> RepoFuture<'a, Vec<(ids::MapId, u64)>> {
        self.inner.characters.count_on_maps(maps)
    }
}

/// Waits until `done` holds, at most [`CLOSE_WAIT`].
async fn eventually(mut done: impl FnMut() -> bool) -> bool {
    let deadline = tokio::time::Instant::now() + CLOSE_WAIT;
    while !done() {
        if tokio::time::Instant::now() >= deadline {
            return false;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    true
}

async fn a_slow_account_lookup_cannot_outlast_the_login_on(repos: Repositories) {
    let stalling = Stalling::over(repos);
    let mut config = test_config();
    config.timeouts.login = Duration::from_secs(1);
    // One connection per address: a login stuck in storage would keep the next one out.
    config.limits.connections_per_address = 1;
    let server = TestServer::start(config, stalling.repositories()).await.unwrap();
    let id = server.account("alice", "secret").await;
    stalling.logins.store(true, Ordering::Relaxed);
    // Closed at the deadline without an answer, although the lookup never answers; no session was issued.
    let started = tokio::time::Instant::now();
    assert!(matches!(
        server.login("alice", "secret").await.unwrap(),
        LoginAnswer::Nothing
    ));
    assert!(started.elapsed() < CLOSE_WAIT);
    assert!(server.lobby.sessions().get(id).is_none());
    // The connection's place is free again.
    stalling.logins.store(false, Ordering::Relaxed);
    let again = server.login("alice", "secret").await.unwrap();
    assert!(matches!(again, LoginAnswer::Granted(_)), "{again:?}");
}

async fn a_slow_ban_lookup_cannot_outlast_the_handshake_on(repos: Repositories) {
    let stalling = Stalling::over(repos);
    let mut config = test_config();
    config.timeouts.handshake = Duration::from_secs(1);
    let server = TestServer::start(config, stalling.repositories()).await.unwrap();
    let id = server.account("alice", "secret").await;
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    stalling.bans.store(true, Ordering::Relaxed);
    let mut client = ChannelClient::connect(server.channel_addr(1), granted.key, "alice", "secret", granted.region)
        .await
        .unwrap();
    // Closed at the deadline, although the ban lookup never answers; the session was not claimed.
    assert!(client.closed_within(CLOSE_WAIT).await);
    assert!(!server.lobby.sessions().is_online(id, tokio::time::Instant::now()));
    assert_eq!(server.lobby.sessions().on_channel(ids::ChannelId::new(1)), 0);
}

/// A login stuck in storage does not hear the shutdown (its own deadline bounds it): the stop cancels it after the
/// grace period.
async fn the_shutdown_cancels_a_stalled_login_on(repos: Repositories) {
    let stalling = Stalling::over(repos);
    let mut config = test_config();
    config.timeouts.login = Duration::from_secs(600);
    let server = TestServer::start(config, stalling.repositories()).await.unwrap();
    let id = server.account("alice", "secret").await;
    stalling.logins.store(true, Ordering::Relaxed);
    let addr = server.login_addr();
    let login = tokio::spawn(async move {
        testkit::client::login(addr, &testkit::client::password_login("alice", "secret", None)).await
    });
    assert!(eventually(|| stalling.stalled() == 1).await);
    let sessions = Arc::clone(server.lobby.sessions());
    let stopped = server.lobby.stop(Duration::from_secs(1)).await;
    assert_eq!(stopped, Stopped::Cancelled(1));
    assert!(sessions.get(id).is_none());
    let _ = login.await;
}

/// A character screen waiting on storage still hears the shutdown: it ends at once, and its session with it.
async fn the_shutdown_ends_a_stalled_character_screen_and_its_session_on(repos: Repositories) {
    let stalling = Stalling::over(repos);
    let server = TestServer::start(test_config(), stalling.repositories()).await.unwrap();
    let id = server.account("alice", "secret").await;
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    // The handshake claims the session, then the character list never comes.
    stalling.lists.store(true, Ordering::Relaxed);
    let _client = ChannelClient::connect(server.channel_addr(1), granted.key, "alice", "secret", granted.region)
        .await
        .unwrap();
    let sessions = Arc::clone(server.lobby.sessions());
    assert!(eventually(|| sessions.is_online(id, tokio::time::Instant::now())).await);
    let stopped = server.lobby.stop(Duration::from_secs(4)).await;
    assert_eq!(stopped, Stopped::Drained);
    assert!(sessions.get(id).is_none());
    assert_eq!(sessions.on_channel(ids::ChannelId::new(1)), 0);
}

/// A storage call of the character screen that never answers.
#[derive(Debug, Clone, Copy)]
enum StalledQuery {
    /// The first character list, right after the claim.
    List,
    /// `Char_NEW`'s insert.
    Create,
    /// `Char_DEL`'s update.
    Delete,
    /// `select`'s lookup.
    Select,
}

const STALLED_QUERIES: [StalledQuery; 4] = [
    StalledQuery::List,
    StalledQuery::Create,
    StalledQuery::Delete,
    StalledQuery::Select,
];

/// Enters channel 1 as alice (who has a character in slot 0) and leaves the screen waiting on `query`.
async fn stall_on(server: &TestServer, stalling: &Stalling, query: StalledQuery) -> ChannelClient {
    let before = stalling.stalled();
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    let flag = match query {
        StalledQuery::List => &stalling.lists,
        StalledQuery::Create => &stalling.creations,
        StalledQuery::Delete => &stalling.deletions,
        StalledQuery::Select => &stalling.slots,
    };
    if matches!(query, StalledQuery::List) {
        flag.store(true, Ordering::Relaxed);
    }
    let mut client = ChannelClient::connect(server.channel_addr(1), granted.key, "alice", "secret", granted.region)
        .await
        .unwrap();
    if !matches!(query, StalledQuery::List) {
        assert_eq!(client.character_list().await.unwrap().len(), 1);
        flag.store(true, Ordering::Relaxed);
        let packet = match query {
            StalledQuery::Create => "Char_NEW Second 1 0 0 0",
            StalledQuery::Delete => "Char_DEL 0 secret",
            _ => "select 0",
        };
        client.send(packet).await.unwrap();
    }
    assert!(eventually(|| stalling.stalled() > before).await, "{query:?}");
    client
}

/// The session is gone and the account signs in again (no `failc 4`), without a shutdown.
async fn released(server: &TestServer, stalling: &Stalling, id: AccountId) {
    let sessions = Arc::clone(server.lobby.sessions());
    assert!(eventually(|| sessions.get(id).is_none()).await);
    assert_eq!(sessions.on_channel(ids::ChannelId::new(1)), 0);
    for flag in [
        &stalling.lists,
        &stalling.creations,
        &stalling.deletions,
        &stalling.slots,
    ] {
        flag.store(false, Ordering::Relaxed);
    }
    let (client, list) = server.enter("alice", "secret").await.unwrap();
    assert_eq!(list.len(), 1);
    client.close().await;
    assert!(eventually(|| sessions.get(id).is_none()).await);
}

async fn alice_with_a_character(server: &TestServer) -> AccountId {
    let id = server.account("alice", "secret").await;
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    client.send("Char_NEW Alice 0 0 0 0").await.unwrap();
    assert_eq!(client.character_list().await.unwrap().len(), 1);
    client.close().await;
    let sessions = Arc::clone(server.lobby.sessions());
    assert!(eventually(|| sessions.get(id).is_none()).await);
    id
}

/// Council round 3: the screen claimed the session, then waited on storage without reading the connection, so a
/// client that left kept its channel place and the account got `failc 4` until the query answered.
async fn a_stalled_screen_query_releases_the_session_when_the_client_leaves_on(repos: Repositories) {
    let stalling = Stalling::over(repos);
    let mut config = test_config();
    // Only the client's leaving can end the wait within the test.
    config.timeouts.idle = Duration::from_secs(600);
    // The creation must reach its insert.
    config.creation_cooldown = Duration::ZERO;
    let server = TestServer::start(config, stalling.repositories()).await.unwrap();
    let id = alice_with_a_character(&server).await;
    for query in STALLED_QUERIES {
        let client = stall_on(&server, &stalling, query).await;
        let sessions = Arc::clone(server.lobby.sessions());
        assert!(sessions.is_online(id, tokio::time::Instant::now()), "{query:?}");
        client.close().await;
        released(&server, &stalling, id).await;
    }
}

/// A client that stays but whose query never answers is closed at the deadline (the idle timeout), keep-alives or
/// not, and its session ends.
async fn a_stalled_screen_query_releases_the_session_at_its_deadline_on(repos: Repositories) {
    let stalling = Stalling::over(repos);
    let mut config = test_config();
    config.timeouts.idle = Duration::from_secs(1);
    config.creation_cooldown = Duration::ZERO;
    let server = TestServer::start(config, stalling.repositories()).await.unwrap();
    let id = alice_with_a_character(&server).await;
    for query in STALLED_QUERIES {
        let mut client = stall_on(&server, &stalling, query).await;
        // A keep-alive does not move the deadline of a query.
        client.send("0").await.unwrap();
        assert!(client.closed_within(CLOSE_WAIT).await, "{query:?}");
        released(&server, &stalling, id).await;
    }
}

/// Council round 1 of Phase 2: after the target channel claimed a move, the `DAC` slot lookup waited on storage without
/// reading the connection, so a client that left kept the session on the channel until the handshake's deadline.
async fn a_stalled_cross_channel_slot_lookup_releases_the_session_when_the_client_leaves_on(repos: Repositories) {
    let stalling = Stalling::over(repos);
    let mut config = test_config();
    // Only the client's leaving can end the wait within the test.
    config.timeouts.handshake = Duration::from_secs(600);
    let server = TestServer::start(config, stalling.repositories()).await.unwrap();
    let id = alice_with_a_character(&server).await;
    let granted = server.login("alice", "secret").await.unwrap().granted().unwrap();
    let (mut client, _) = server.enter_with(&granted, "alice", "secret", 1).await.unwrap();
    client.send("select 0").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), "OK");
    client.send("game_start").await.unwrap();
    server.world.wait_for(1, CLOSE_WAIT).await;
    let Some(testkit::harness::WorldEvent::Entered(entry, _)) = server.world.events().first().cloned() else {
        panic!("not in the world");
    };
    entry.session.grant_channel_move(ids::ChannelId::new(2)).unwrap();
    entry.outbox.close();
    assert!(client.closed_within(CLOSE_WAIT).await);
    let sessions = Arc::clone(server.lobby.sessions());
    assert!(
        eventually(|| matches!(
            sessions.get(id).map(|s| s.state),
            Some(lobby::SessionState::Moving { .. })
        ))
        .await
    );

    stalling.slots.store(true, Ordering::Relaxed);
    let before = stalling.stalled();
    let key = granted.key;
    let moved = ChannelClient::connect_with_lines(
        server.channel_addr(2),
        &key.get().to_string(),
        key,
        &["DAC alice 0"],
        granted.region,
    )
    .await
    .unwrap();
    assert!(eventually(|| stalling.stalled() > before).await);
    assert_eq!(sessions.on_channel(ids::ChannelId::new(2)), 1);
    moved.close().await;
    assert!(eventually(|| sessions.get(id).is_none()).await);
    assert_eq!(sessions.on_channel(ids::ChannelId::new(2)), 0);
    stalling.slots.store(false, Ordering::Relaxed);
}

/// Greptile on pull request #3: the cooldown started only once the insert had answered, so a client that left while
/// the insert committed could create again right after reconnecting. The cooldown is reserved before the insert and
/// kept whenever the insert's outcome is not a refusal (`docs/spec/characters/selection.md` §3.1).
async fn a_creation_stored_without_a_reply_still_starts_the_cooldown_on(repos: Repositories) {
    let stalling = Stalling::over(repos);
    let mut config = test_config();
    config.timeouts.idle = Duration::from_secs(600);
    config.creation_cooldown = Duration::from_secs(20 * 60);
    let server = TestServer::start(config, stalling.repositories()).await.unwrap();
    let id = server.account("alice", "secret").await;
    let (mut client, list) = server.enter("alice", "secret").await.unwrap();
    assert!(list.is_empty());
    stalling.stored_creations.store(true, Ordering::Relaxed);
    let before = stalling.stalled();
    client.send("Char_NEW Hero 0 0 0 0").await.unwrap();
    assert!(eventually(|| stalling.stalled() > before).await);
    client.close().await;
    let sessions = Arc::clone(server.lobby.sessions());
    assert!(eventually(|| sessions.get(id).is_none()).await);
    stalling.stored_creations.store(false, Ordering::Relaxed);
    // The character was stored; a second creation right after reconnecting meets the cooldown.
    let (mut client, list) = server.enter("alice", "secret").await.unwrap();
    assert_eq!(list.len(), 1);
    client.send("Char_NEW Second 1 0 0 0").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), info(&texts().cooldown(20)));
}

/// A world that panics where it is told to.
struct Panicking {
    on_entry: bool,
}

impl WorldGate for Panicking {
    fn enter(&self, entry: WorldEntry) -> Result<WorldLink, WorldRefused> {
        assert!(!self.on_entry, "the test world panics on entry");
        // The world's end of the queue is dropped: the client's next packet would end the connection.
        Ok(entry.link(LinkId::new(1), Waker::noop().clone()).0)
    }

    fn leave(&self, _: WorldExit, _: ExitCompletion) {
        assert!(self.on_entry, "the test world panics on exit");
    }
}

async fn panicking_world_case(repos: Repositories, on_entry: bool) {
    let world: Arc<dyn WorldGate> = Arc::new(Panicking { on_entry });
    let server = TestServer::start_with_world(test_config(), repos, Some(world))
        .await
        .unwrap();
    let id = server.account("alice", "secret").await;
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    client.send("Char_NEW Alice 0 0 0 0").await.unwrap();
    assert_eq!(client.character_list().await.unwrap().len(), 1);
    client.send("select 0").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), "OK");
    client.send("game_start").await.unwrap();
    if on_entry {
        assert!(client.closed_within(CLOSE_WAIT).await);
    } else {
        // In the world; the end of the connection reaches the panicking exit.
        client.close().await;
    }
    let sessions = Arc::clone(server.lobby.sessions());
    assert!(eventually(|| sessions.get(id).is_none()).await);
    assert_eq!(sessions.on_channel(ids::ChannelId::new(1)), 0);
    // The account signs in again: no `failc 4`.
    let again = server.login("alice", "secret").await.unwrap();
    assert!(
        !matches!(again, LoginAnswer::Refused(LoginRefusal::AlreadyConnected)),
        "{again:?}"
    );
    assert!(matches!(again, LoginAnswer::Granted(_)), "{again:?}");
}

async fn a_world_that_panics_on_entry_does_not_keep_the_session_on(repos: Repositories) {
    panicking_world_case(repos, true).await;
}

async fn a_world_that_panics_on_exit_does_not_keep_the_session_on(repos: Repositories) {
    panicking_world_case(repos, false).await;
}

/// Y10: starting items that cannot be placed refuse the creation (the taken-name dialog, as a failed store), never
/// make a character without its items.
#[test]
fn starting_items_that_cannot_be_placed_refuse_the_creation() {
    on_memory(starting_items_that_cannot_be_placed_refuse_the_creation_on);
}

/// A world whose content's starting items do not fit.
struct Unplaceable;

impl WorldGate for Unplaceable {
    fn enter(&self, _: WorldEntry) -> Result<WorldLink, WorldRefused> {
        Err(WorldRefused)
    }

    fn leave(&self, _: WorldExit, _: ExitCompletion) {}

    fn starting_items(&self, _: ids::Class) -> Result<lobby::StartingItems, &'static str> {
        Err("a character's pocket has no free slot for an item")
    }
}

async fn starting_items_that_cannot_be_placed_refuse_the_creation_on(repos: Repositories) {
    let world: Arc<dyn WorldGate> = Arc::new(Unplaceable);
    let server = TestServer::start_with_world(test_config(), repos, Some(world))
        .await
        .unwrap();
    server.account("alice", "secret").await;
    let (mut client, list) = server.enter("alice", "secret").await.unwrap();
    assert!(list.is_empty());
    client.send("Char_NEW Hero 0 0 0 0").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), info(&texts().name_taken));
    // Nothing was stored, and no cooldown started: the list is still empty.
    client.send("Char_NEW Hero 0 0 0 0").await.unwrap();
    assert_eq!(client.recv().await.unwrap(), info(&texts().name_taken));
}

/// PR #12 P3: the lobby keeps the world's hold on a new character's starting items until the character is stored, so
/// a content change removing one of their definitions, which waits for the hold, counts the stored character.
#[test]
fn the_hold_on_the_starting_items_lasts_until_the_character_is_stored() {
    on_memory(the_hold_on_the_starting_items_lasts_until_the_character_is_stored_on);
}

/// A world whose hold, as it is dropped, looks how many characters the account has stored.
struct Holding {
    repos: Repositories,
    account: Arc<std::sync::Mutex<Option<AccountId>>>,
    stored_at_drop: Arc<std::sync::Mutex<Option<usize>>>,
}

/// The hold: its drop reads the store (the memory store answers at once).
struct Probe {
    repos: Repositories,
    account: AccountId,
    stored_at_drop: Arc<std::sync::Mutex<Option<usize>>>,
}

impl Drop for Probe {
    fn drop(&mut self) {
        let mut listed = std::pin::pin!(self.repos.characters.list_characters(self.account));
        let mut context = std::task::Context::from_waker(Waker::noop());
        let std::task::Poll::Ready(Ok(characters)) = listed.as_mut().poll(&mut context) else {
            panic!("the memory store answers at once")
        };
        *self.stored_at_drop.lock().unwrap() = Some(characters.len());
    }
}

impl WorldGate for Holding {
    fn enter(&self, _: WorldEntry) -> Result<WorldLink, WorldRefused> {
        Err(WorldRefused)
    }

    fn leave(&self, _: WorldExit, _: ExitCompletion) {}

    fn starting_items(&self, _: ids::Class) -> Result<lobby::StartingItems, &'static str> {
        let account = self.account.lock().unwrap().expect("the account exists");
        Ok(lobby::StartingItems {
            items: Vec::new(),
            skills: Vec::new(),
            hold: Some(Box::new(Probe {
                repos: self.repos.clone(),
                account,
                stored_at_drop: Arc::clone(&self.stored_at_drop),
            })),
        })
    }
}

async fn the_hold_on_the_starting_items_lasts_until_the_character_is_stored_on(repos: Repositories) {
    let account = Arc::new(std::sync::Mutex::new(None));
    let stored_at_drop = Arc::new(std::sync::Mutex::new(None));
    let world: Arc<dyn WorldGate> = Arc::new(Holding {
        repos: repos.clone(),
        account: Arc::clone(&account),
        stored_at_drop: Arc::clone(&stored_at_drop),
    });
    let server = TestServer::start_with_world(test_config(), repos, Some(world))
        .await
        .unwrap();
    *account.lock().unwrap() = Some(server.account("alice", "secret").await);
    let (mut client, _) = server.enter("alice", "secret").await.unwrap();
    client.send("Char_NEW Hero 0 0 0 0").await.unwrap();
    // The new list comes after the store; the hold was dropped by then, after the store.
    let _ = client.recv().await.unwrap();
    assert_eq!(*stored_at_drop.lock().unwrap(), Some(1));
}

/// Devin on pull request #12 (Q2): the hold on the starting items was the connection's, so a client that left while
/// its character was being stored dropped it (with the wait) while the database could still commit: a content change
/// removing a starting item, which waits for the hold, could count no stored character, and the new one got an inert
/// item. The store now owns the hold until it committed: both creations (`Char_NEW`, `Char_NEW_JOB`) keep it past the
/// client's leaving, and let it go once the character is stored.
#[test]
fn the_hold_on_the_starting_items_outlasts_a_client_that_leaves_mid_store() {
    on_memory(the_hold_on_the_starting_items_outlasts_a_client_that_leaves_mid_store_on);
}

async fn the_hold_on_the_starting_items_outlasts_a_client_that_leaves_mid_store_on(repos: Repositories) {
    let stalling = Stalling::over(repos.clone());
    let account = Arc::new(std::sync::Mutex::new(None));
    let stored_at_drop = Arc::new(std::sync::Mutex::new(None));
    let world: Arc<dyn WorldGate> = Arc::new(Holding {
        repos: repos.clone(),
        account: Arc::clone(&account),
        stored_at_drop: Arc::clone(&stored_at_drop),
    });
    let mut config = test_config();
    // Only the client's leaving ends the wait.
    config.timeouts.idle = Duration::from_secs(600);
    config.creation_cooldown = Duration::ZERO;
    let server = TestServer::start_with_world(config, stalling.repositories(), Some(world))
        .await
        .unwrap();
    let id = server.account("alice", "secret").await;
    *account.lock().unwrap() = Some(id);
    // A level-80 character, so a martial artist may be made.
    let mut veteran = persistence::StartingValues::adventurer();
    veteran.stats.level = 80;
    repos
        .characters
        .create_character(NewCharacter::new(
            id,
            CharacterSlot::new(2),
            persistence::CharacterName::new("Veteran").unwrap(),
            (ids::Gender::Male, ids::HairStyle::A, ids::HairColor::new(0)),
            &veteran,
        ))
        .await
        .unwrap();
    let sessions = Arc::clone(server.lobby.sessions());
    for (stored, packet) in [(2, "Char_NEW Hero 0 0 0 0"), (3, "Char_NEW_JOB Fighter 1 0 0 0 1")] {
        *stored_at_drop.lock().unwrap() = None;
        let (mut client, _) = server.enter("alice", "secret").await.unwrap();
        stalling.held_creations.store(true, Ordering::Relaxed);
        let before = stalling.stalled();
        client.send(packet).await.unwrap();
        assert!(eventually(|| stalling.stalled() > before).await, "{packet}");
        // The client leaves while the store waits; its connection ends.
        client.close().await;
        assert!(eventually(|| sessions.get(id).is_none()).await, "{packet}");
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert_eq!(
            *stored_at_drop.lock().unwrap(),
            None,
            "{packet}: held while the store may commit"
        );
        stalling.held_creations.store(false, Ordering::Relaxed);
        stalling.writes.add_permits(1);
        assert!(
            eventually(|| stored_at_drop.lock().unwrap().is_some()).await,
            "{packet}"
        );
        assert_eq!(
            *stored_at_drop.lock().unwrap(),
            Some(stored),
            "{packet}: let go once stored"
        );
    }
}
