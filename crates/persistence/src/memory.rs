//! [`MemoryStore`]: the in-memory backend, for the simulator and fast tests.
//!
//! It keeps the same rules as the PostgreSQL schema (unique names without case among live characters, one live
//! character per slot, soft deletion, foreign keys to accounts), checked under one lock, so every call is atomic. The
//! shared test suite holds both backends to the same results.

use crate::account::{Account, Ban, LoginName, NewAccount, NewBan};
use crate::character::{Character, CharacterSnapshot, NewCharacter};
use crate::error::{CreateAccountError, CreateCharacterError, ReplaceCharactersError, RepoError, SaveCharacterError};
use crate::launcher::{LauncherCodeDigest, NewLauncherToken, StoredLauncherToken};
use crate::repository::{
    AccountRepository, CharacterRepository, ReplaceAccount, Replaced, RepoFuture, Repositories, check_replacements,
};
use crate::time::Timestamp;
use ids::{AccountId, CharacterId, CharacterSlot, MapId};
use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard, PoisonError};

/// The in-memory backend. Nothing survives the process.
#[derive(Debug, Default)]
pub struct MemoryStore {
    state: Mutex<State>,
}

#[derive(Debug, Default)]
struct State {
    /// Indexed by `AccountId - 1`: IDs are handed out in order from 1, like an identity column.
    accounts: Vec<Account>,
    bans: Vec<StoredBan>,
    /// Indexed by `CharacterId - 1`; deleted characters stay, as rows do.
    characters: Vec<StoredCharacter>,
    launcher_tokens: Vec<StoredLauncherToken>,
}

#[derive(Debug)]
struct StoredBan {
    ban: Ban,
    /// When and why it was lifted, as the `lifted_at` and `lift_reason` columns.
    lifted: Option<(Timestamp, String)>,
}

#[derive(Debug)]
struct StoredCharacter {
    character: Character,
    deleted_at: Option<Timestamp>,
}

impl MemoryStore {
    /// An empty store.
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Both repositories over a new empty store.
    #[must_use]
    pub fn repositories() -> Repositories {
        Repositories::of(Self::new())
    }

    fn state(&self) -> MutexGuard<'_, State> {
        // No call panics while holding the lock, and every call leaves the state consistent before any step that
        // could; a poisoned lock would come from a bug in a test, and its state is still valid.
        self.state.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl State {
    fn account(&self, id: AccountId) -> Option<&Account> {
        let index = usize::try_from(id.get().checked_sub(1)?).ok()?;
        self.accounts.get(index)
    }

    fn live_characters(&self) -> impl Iterator<Item = &Character> {
        self.characters
            .iter()
            .filter(|c| c.deleted_at.is_none())
            .map(|c| &c.character)
    }

    fn live_character_mut(&mut self, id: CharacterId) -> Option<&mut Character> {
        let index = usize::try_from(id.get().checked_sub(1)?).ok()?;
        let stored = self.characters.get_mut(index)?;
        stored.deleted_at.is_none().then_some(&mut stored.character)
    }

    fn live_in_slot(&self, account: AccountId, slot: CharacterSlot) -> Option<&Character> {
        self.live_characters().find(|c| c.account == account && c.slot == slot)
    }
}

/// The next ID of a table that has `len` rows.
fn next_id(len: usize) -> u64 {
    // A `Vec` never holds more than `isize::MAX` elements, so this fits.
    u64::try_from(len).unwrap_or(u64::MAX).saturating_add(1)
}

fn ready<'a, T: Send + 'a, E: Send + 'a>(result: Result<T, E>) -> RepoFuture<'a, T, E> {
    Box::pin(std::future::ready(result))
}

impl AccountRepository for MemoryStore {
    fn create_account(&self, account: NewAccount) -> RepoFuture<'_, Account, CreateAccountError> {
        let mut state = self.state();
        let taken = state
            .accounts
            .iter()
            .any(|a| a.login.as_str().eq_ignore_ascii_case(account.login.as_str()));
        if taken {
            return ready(Err(CreateAccountError::LoginTaken));
        }
        let stored = Account {
            id: AccountId::new(next_id(state.accounts.len())),
            login: account.login,
            credential: account.credential,
            role: account.role,
            status: account.status,
        };
        state.accounts.push(stored.clone());
        ready(Ok(stored))
    }

    fn find_by_login<'a>(&'a self, login: &'a LoginName) -> RepoFuture<'a, Option<Account>> {
        let found = self.state().accounts.iter().find(|a| a.login == *login).cloned();
        ready(Ok(found))
    }

    fn find_by_id(&self, id: AccountId) -> RepoFuture<'_, Option<Account>> {
        ready(Ok(self.state().account(id).cloned()))
    }

    fn add_ban(&self, ban: NewBan) -> RepoFuture<'_, ()> {
        let mut state = self.state();
        if state.account(ban.account).is_none() {
            return ready(Err(RepoError::UnknownAccount));
        }
        state.bans.push(StoredBan { ban, lifted: None });
        ready(Ok(()))
    }

    fn active_ban(&self, account: AccountId, now: Timestamp) -> RepoFuture<'_, Option<Ban>> {
        let state = self.state();
        let found = state
            .bans
            .iter()
            .filter(|b| b.lifted.is_none() && b.ban.account == account && b.ban.in_force_at(now))
            .map(|b| &b.ban)
            // A permanent ban (`None`) ends last; `Option`'s order puts `None` first, so compare it reversed.
            .max_by_key(|b| (b.ends_at.is_none(), b.ends_at))
            .cloned();
        ready(Ok(found))
    }

    fn lift_bans<'a>(&'a self, account: AccountId, reason: &'a str, now: Timestamp) -> RepoFuture<'a, u64> {
        let mut state = self.state();
        let mut lifted = 0;
        for stored in &mut state.bans {
            let current_or_future = stored.ban.ends_at.is_none_or(|end| now < end);
            if stored.lifted.is_none() && stored.ban.account == account && current_or_future {
                stored.lifted = Some((now, reason.to_owned()));
                lifted += 1;
            }
        }
        ready(Ok(lifted))
    }

    fn issue_launcher_token(&self, token: NewLauncherToken) -> RepoFuture<'_, ()> {
        let mut state = self.state();
        if state.account(token.account).is_none() {
            return ready(Err(RepoError::UnknownAccount));
        }
        // As the primary key of `launcher_tokens`: any token with the code, dead ones included (the statement that
        // would remove them fails as a whole there).
        if state.launcher_tokens.iter().any(|t| t.token.code == token.code) {
            return ready(Err(RepoError::LauncherCodeTaken));
        }
        let (account, issued_at) = (token.account, token.issued_at);
        state
            .launcher_tokens
            .retain(|t| t.token.account != account || t.signs_in_at(issued_at));
        state.launcher_tokens.push(StoredLauncherToken {
            token,
            accepted_until: None,
        });
        ready(Ok(()))
    }

    fn redeem_launcher_token<'a>(
        &'a self,
        code: &'a LauncherCodeDigest,
        now: Timestamp,
        accept_until: Timestamp,
    ) -> RepoFuture<'a, Option<AccountId>> {
        let mut state = self.state();
        let redeemed = state
            .launcher_tokens
            .iter_mut()
            .find(|t| t.token.code == *code && t.signs_in_at(now))
            .map(|t| {
                t.accepted_until = Some(accept_until);
                t.token.account
            });
        ready(Ok(redeemed))
    }
}

impl CharacterRepository for MemoryStore {
    fn list_characters(&self, account: AccountId) -> RepoFuture<'_, Vec<Character>> {
        let state = self.state();
        let mut list: Vec<Character> = state
            .live_characters()
            .filter(|c| c.account == account)
            .cloned()
            .collect();
        list.sort_by_key(|c| c.slot);
        ready(Ok(list))
    }

    fn character_in_slot(&self, account: AccountId, slot: CharacterSlot) -> RepoFuture<'_, Option<Character>> {
        ready(Ok(self.state().live_in_slot(account, slot).cloned()))
    }

    fn create_character(&self, character: NewCharacter) -> RepoFuture<'_, Character, CreateCharacterError> {
        if let Err(e) = character.check_storable() {
            return ready(Err(e.into()));
        }
        let mut state = self.state();
        if state.account(character.account).is_none() {
            return ready(Err(RepoError::UnknownAccount.into()));
        }
        if state.live_in_slot(character.account, character.slot).is_some() {
            return ready(Err(CreateCharacterError::SlotTaken));
        }
        if state.live_characters().any(|c| c.name.same_as(&character.name)) {
            return ready(Err(CreateCharacterError::NameTaken));
        }
        let stored = character.into_character(CharacterId::new(next_id(state.characters.len())));
        state.characters.push(StoredCharacter {
            character: stored.clone(),
            deleted_at: None,
        });
        ready(Ok(stored))
    }

    fn delete_character(
        &self,
        account: AccountId,
        slot: CharacterSlot,
        now: Timestamp,
    ) -> RepoFuture<'_, Option<CharacterId>> {
        let mut state = self.state();
        let found = state
            .characters
            .iter_mut()
            .find(|c| c.deleted_at.is_none() && c.character.account == account && c.character.slot == slot);
        let deleted = found.map(|c| {
            c.deleted_at = Some(now);
            c.character.id
        });
        ready(Ok(deleted))
    }

    fn save_character(&self, snapshot: CharacterSnapshot, version: u64) -> RepoFuture<'_, (), SaveCharacterError> {
        if let Err(e) = snapshot.stats.check_storable() {
            return ready(Err(e.into()));
        }
        if i64::try_from(version).is_err() {
            return ready(Err(RepoError::Unstorable {
                column: "characters.save_version",
            }
            .into()));
        }
        let mut state = self.state();
        let Some(stored) = state.live_character_mut(snapshot.id) else {
            return ready(Err(SaveCharacterError::UnknownCharacter));
        };
        if version <= stored.save_version {
            return ready(Err(SaveCharacterError::Stale));
        }
        stored.stats = snapshot.stats;
        stored.save_version = version;
        ready(Ok(()))
    }

    fn replace_characters(
        &self,
        account: ReplaceAccount,
        characters: Vec<NewCharacter>,
        save_version: u64,
        now: Timestamp,
    ) -> RepoFuture<'_, Replaced, ReplaceCharactersError> {
        if let Err(e) = check_replacements(&characters, save_version) {
            return ready(Err(e));
        }
        // Every check before the first change, under the one lock: the step is atomic.
        let mut state = self.state();
        let id = match &account {
            ReplaceAccount::Existing(id) => {
                if state.account(*id).is_none() {
                    return ready(Err(RepoError::UnknownAccount.into()));
                }
                *id
            }
            ReplaceAccount::New(new) => {
                let taken = state
                    .accounts
                    .iter()
                    .any(|a| a.login.as_str().eq_ignore_ascii_case(new.login.as_str()));
                if taken {
                    return ready(Err(ReplaceCharactersError::LoginTaken));
                }
                AccountId::new(next_id(state.accounts.len()))
            }
        };
        let replaced = |c: &Character| c.account == id && characters.iter().any(|r| r.slot == c.slot);
        let name_kept = characters
            .iter()
            .any(|r| state.live_characters().any(|c| c.name.same_as(&r.name) && !replaced(c)));
        if name_kept {
            return ready(Err(ReplaceCharactersError::NameTaken));
        }
        if let ReplaceAccount::New(new) = account {
            state.accounts.push(Account {
                id,
                login: new.login,
                credential: new.credential,
                role: new.role,
                status: new.status,
            });
        }
        for stored in &mut state.characters {
            if stored.deleted_at.is_none() && replaced(&stored.character) {
                stored.deleted_at = Some(now);
            }
        }
        let mut stored = Vec::with_capacity(characters.len());
        for mut character in characters {
            character.account = id;
            let mut created = character.into_character(CharacterId::new(next_id(state.characters.len())));
            created.save_version = save_version;
            state.characters.push(StoredCharacter {
                character: created.clone(),
                deleted_at: None,
            });
            stored.push(created);
        }
        ready(Ok(Replaced {
            account: id,
            characters: stored,
        }))
    }

    fn count_on_maps<'a>(&'a self, maps: &'a [MapId]) -> RepoFuture<'a, Vec<(MapId, u64)>> {
        let mut counts: BTreeMap<MapId, u64> = BTreeMap::new();
        if !maps.is_empty() {
            for character in self.state().live_characters() {
                let map = character.stats.position.map;
                if maps.contains(&map) {
                    *counts.entry(map).or_default() += 1;
                }
            }
        }
        ready(Ok(counts.into_iter().collect()))
    }
}
