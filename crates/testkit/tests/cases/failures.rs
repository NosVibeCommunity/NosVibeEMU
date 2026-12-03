//! Connections that end the hard way: storage that never answers, a world that panics, the shutdown cancelling work
//! in progress (`docs/spec/connection/sessions.md` §3 and §7). The session must end every time, or the account could
//! never sign in again (`failc 4`). Memory backend only: the storage is a stand-in that stalls on purpose.

use crate::support::{CLOSE_WAIT, on_memory};
use ids::{AccountId, CharacterId, CharacterSlot};
use lobby::{Stopped, WorldEntry, WorldExit, WorldGate, WorldRefused};
use packets::login::LoginRefusal;
use persistence::{
    Account, AccountRepository, Ban, Character, CharacterRepository, CreateAccountError, CreateCharacterError,
    LauncherCodeDigest, LoginName, NewAccount, NewBan, NewCharacter, NewLauncherToken, RepoFuture, Repositories,
    Timestamp,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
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
fn the_shutdown_cancels_a_stalled_connection_and_ends_its_session() {
    on_memory(the_shutdown_cancels_a_stalled_connection_and_ends_its_session_on);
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
}

fn never<'a, T: Send + 'a, E: Send + 'a>() -> RepoFuture<'a, T, E> {
    Box::pin(std::future::pending())
}

impl Stalling {
    fn over(inner: Repositories) -> Arc<Self> {
        Arc::new(Self {
            inner,
            logins: AtomicBool::new(false),
            bans: AtomicBool::new(false),
            lists: AtomicBool::new(false),
        })
    }

    fn repositories(self: &Arc<Self>) -> Repositories {
        Repositories {
            accounts: Arc::clone(self) as Arc<dyn AccountRepository>,
            characters: Arc::clone(self) as Arc<dyn CharacterRepository>,
        }
    }
}

impl AccountRepository for Stalling {
    fn create_account(&self, account: NewAccount) -> RepoFuture<'_, Account, CreateAccountError> {
        self.inner.accounts.create_account(account)
    }

    fn find_by_login<'a>(&'a self, login: &'a LoginName) -> RepoFuture<'a, Option<Account>> {
        if self.logins.load(Ordering::Relaxed) {
            return never();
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
            return never();
        }
        self.inner.accounts.active_ban(account, now)
    }

    fn lift_bans<'a>(&'a self, account: AccountId, reason: &'a str, now: Timestamp) -> RepoFuture<'a, u64> {
        self.inner.accounts.lift_bans(account, reason, now)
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
            return never();
        }
        self.inner.characters.list_characters(account)
    }

    fn character_in_slot(&self, account: AccountId, slot: CharacterSlot) -> RepoFuture<'_, Option<Character>> {
        self.inner.characters.character_in_slot(account, slot)
    }

    fn create_character(&self, character: NewCharacter) -> RepoFuture<'_, Character, CreateCharacterError> {
        self.inner.characters.create_character(character)
    }

    fn delete_character(
        &self,
        account: AccountId,
        slot: CharacterSlot,
        now: Timestamp,
    ) -> RepoFuture<'_, Option<CharacterId>> {
        self.inner.characters.delete_character(account, slot, now)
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
    assert!(!server.lobby.sessions().is_on_channel(id));
    assert_eq!(server.lobby.sessions().on_channel(ids::ChannelId::new(1)), 0);
}

async fn the_shutdown_cancels_a_stalled_connection_and_ends_its_session_on(repos: Repositories) {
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
    assert!(eventually(|| sessions.is_on_channel(id)).await);
    // Three seconds to end on its own (it cannot), one for the cancellation.
    let stopped = server.lobby.stop(Duration::from_secs(4)).await;
    assert_eq!(stopped, Stopped::Cancelled(1));
    assert!(sessions.get(id).is_none());
    assert_eq!(sessions.on_channel(ids::ChannelId::new(1)), 0);
}

/// A world that panics where it is told to.
struct Panicking {
    on_entry: bool,
}

impl WorldGate for Panicking {
    fn enter(&self, _: WorldEntry) -> Result<(), WorldRefused> {
        assert!(!self.on_entry, "the test world panics on entry");
        Ok(())
    }

    fn leave(&self, _: WorldExit) {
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
