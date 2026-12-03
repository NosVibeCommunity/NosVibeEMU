//! The repository traits: the boundary between the server and a storage backend.
//!
//! The methods return [`RepoFuture`], a boxed future, instead of being `async fn`: a trait with `async fn` cannot be
//! used as `dyn`, and plan §5.1 stops generics at crate boundaries, so callers hold `Arc<dyn AccountRepository>`. One
//! allocation per call is nothing next to a database round trip, and these calls are not on a per-packet hot path
//! (login, the character screen, saves). The `async-trait` crate is not used (`AGENTS.md` §6).

use crate::account::{Account, Ban, LoginName, NewAccount, NewBan};
use crate::character::{Character, CharacterSnapshot, NewCharacter};
use crate::error::{CreateAccountError, CreateCharacterError, RepoError, SaveCharacterError};
use crate::launcher::{LauncherCodeDigest, NewLauncherToken};
use crate::time::Timestamp;
use ids::{AccountId, CharacterId, CharacterSlot};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// The future a repository method returns: `Send`, so it can run on any runtime thread.
pub type RepoFuture<'a, T, E = RepoError> = Pin<Box<dyn Future<Output = Result<T, E>> + Send + 'a>>;

/// Accounts and their bans.
pub trait AccountRepository: Send + Sync {
    /// Stores a new account.
    ///
    /// Fails with [`CreateAccountError::LoginTaken`] when another account has the same login name without case.
    fn create_account(&self, account: NewAccount) -> RepoFuture<'_, Account, CreateAccountError>;

    /// The account with exactly this login name (case matters), if any.
    fn find_by_login<'a>(&'a self, login: &'a LoginName) -> RepoFuture<'a, Option<Account>>;

    /// The account with this ID, if any.
    fn find_by_id(&self, id: AccountId) -> RepoFuture<'_, Option<Account>>;

    /// Records a ban. Fails with [`RepoError::UnknownAccount`] when the account does not exist.
    fn add_ban(&self, ban: NewBan) -> RepoFuture<'_, ()>;

    /// The ban in force on the account at `now`, if any ([`Ban::in_force_at`], not lifted). With several, the one that
    /// ends last (a permanent ban first).
    fn active_ban(&self, account: AccountId, now: Timestamp) -> RepoFuture<'_, Option<Ban>>;

    /// Lifts every ban of the account in force at `now` or starting later, recording `reason`. Returns how many it
    /// lifted.
    fn lift_bans<'a>(&'a self, account: AccountId, reason: &'a str, now: Timestamp) -> RepoFuture<'a, u64>;

    /// Stores a launcher token, and removes the account's tokens that can no longer sign in at its issue time.
    /// Fails with [`RepoError::UnknownAccount`] when the account does not exist.
    fn issue_launcher_token(&self, token: NewLauncherToken) -> RepoFuture<'_, ()>;

    /// Redeems the code of a launcher token at `now`, atomically: a token never used signs in before its expiry, and
    /// is then accepted until `accept_until`; an accepted token signs in again before the end of its window, which
    /// moves to `accept_until`. Returns the token's account, or `None` when the code does not sign in.
    fn redeem_launcher_token<'a>(
        &'a self,
        code: &'a LauncherCodeDigest,
        now: Timestamp,
        accept_until: Timestamp,
    ) -> RepoFuture<'a, Option<AccountId>>;
}

/// Characters of accounts.
pub trait CharacterRepository: Send + Sync {
    /// The live (not deleted) characters of an account, by slot.
    fn list_characters(&self, account: AccountId) -> RepoFuture<'_, Vec<Character>>;

    /// The live character in a slot of an account, if any.
    fn character_in_slot(&self, account: AccountId, slot: CharacterSlot) -> RepoFuture<'_, Option<Character>>;

    /// Stores a new character with save version 0, atomically: of two concurrent calls for the same slot or the same
    /// name, exactly one succeeds.
    ///
    /// Fails with [`CreateCharacterError::SlotTaken`] when the account has a live character in the slot (checked
    /// first), [`CreateCharacterError::NameTaken`] when a live character of any account has the name without case,
    /// and [`RepoError::UnknownAccount`] when the account does not exist.
    fn create_character(&self, character: NewCharacter) -> RepoFuture<'_, Character, CreateCharacterError>;

    /// Deletes the live character in a slot of an account, at `now`. Returns its ID, or `None` when the slot is empty.
    ///
    /// The deletion is soft, as in the reference server: the row stays (for audits and the event log) and is hidden
    /// from every query; its slot and its name are free again at once.
    fn delete_character(
        &self,
        account: AccountId,
        slot: CharacterSlot,
        now: Timestamp,
    ) -> RepoFuture<'_, Option<CharacterId>>;

    /// Writes `snapshot` (the core columns and `extra`) over the live character with its ID, and stores `version` as
    /// its save version, atomically, only when `version` is above the stored one: of two saves, the higher version
    /// wins whatever order they land in (plan §9). Versions may skip numbers.
    ///
    /// Fails with [`SaveCharacterError::Stale`] when the stored version is `version` or higher (nothing is written),
    /// [`SaveCharacterError::UnknownCharacter`] when no live character has the ID, and [`RepoError::Unstorable`] when
    /// a value or the version does not fit its column.
    fn save_character(&self, snapshot: CharacterSnapshot, version: u64) -> RepoFuture<'_, (), SaveCharacterError>;
}

/// Both repositories of one backend, shared.
#[derive(Clone)]
pub struct Repositories {
    /// Accounts and bans.
    pub accounts: Arc<dyn AccountRepository>,
    /// Characters.
    pub characters: Arc<dyn CharacterRepository>,
}

impl Repositories {
    /// The repositories of a backend that implements both. Callers use
    /// [`Database::repositories`](crate::Database::repositories) or
    /// [`MemoryStore::repositories`](crate::MemoryStore::repositories), so nothing outside the crate is generic.
    pub(crate) fn of<B: AccountRepository + CharacterRepository + 'static>(backend: B) -> Self {
        let backend = Arc::new(backend);
        Self {
            accounts: backend.clone(),
            characters: backend,
        }
    }
}

impl std::fmt::Debug for Repositories {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Repositories")
    }
}
