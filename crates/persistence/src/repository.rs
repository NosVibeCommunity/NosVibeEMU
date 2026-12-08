//! The repository traits: the boundary between the server and a storage backend.
//!
//! The methods return [`RepoFuture`], a boxed future, instead of being `async fn`: a trait with `async fn` cannot be
//! used as `dyn`, and plan §5.1 stops generics at crate boundaries, so callers hold `Arc<dyn AccountRepository>`. One
//! allocation per call is nothing next to a database round trip, and these calls are not on a per-packet hot path
//! (login, the character screen, saves). The `async-trait` crate is not used (`AGENTS.md` §6).

use crate::account::{Account, Ban, BanRecord, LoginName, NewAccount, NewBan, Role};
use crate::bazaar::LoadedListing;
use crate::character::{Character, CharacterSnapshot, NewCharacter};
use crate::error::{
    CreateAccountError, CreateCharacterError, ReplaceCharactersError, RepoError, SaveCharacterError, SaveJointError,
};
use crate::family::LoadedFamilyRows;
use crate::gold::AuditData;
use crate::item::{IdRun, StoredItemEvent};
use crate::launcher::{LauncherCodeDigest, NewLauncherToken};
use crate::mail::{NewNote, NoteBox, NoteLimits, SendNoteError, StoredNote, StoredParcel};
use crate::realm::{NamedRelation, RealmAuditData, RealmWrite, RelationRow};
use crate::time::Timestamp;
use ids::{AccountId, CharacterId, CharacterSlot, ItemInstanceId, ItemVnum, MapId};
use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;

/// The account of a character, found by the character's name ([`AccountRepository::account_of_character`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CharacterAccount {
    /// The account.
    pub account: AccountId,
    /// Its role now.
    pub role: Role,
    /// The character.
    pub character: CharacterId,
    /// The character's name as stored.
    pub name: String,
}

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

    /// The account's bans, lifted ones included, newest first (by start, then by the order they were added): at most
    /// [`crate::BAN_HISTORY`] (`account.bans`, decision D176).
    fn bans(&self, account: AccountId) -> RepoFuture<'_, Vec<BanRecord>>;

    /// Sets the account's role (`account.role`, D176): it applies from its next login. Fails with
    /// [`RepoError::UnknownAccount`] when the account does not exist.
    fn set_role(&self, account: AccountId, role: Role) -> RepoFuture<'_, ()>;

    /// The account of the live (not deleted) character named `name` without case, with the character and its name as
    /// stored, and the account's role (`account.ban`, D176: a game master names the player, not the account).
    fn account_of_character<'a>(&'a self, name: &'a str) -> RepoFuture<'a, Option<CharacterAccount>>;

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
    /// The live (not deleted) characters of an account, by slot, each with its worn items (the character list shows
    /// them).
    fn list_characters(&self, account: AccountId) -> RepoFuture<'_, Vec<Character>>;

    /// The live character in a slot of an account, if any, with every item it owns.
    fn character_in_slot(&self, account: AccountId, slot: CharacterSlot) -> RepoFuture<'_, Option<Character>>;

    /// Stores a new character with save version 0 and its items, each numbered from the item sequence and logged as
    /// created (source `start`, key version 0), atomically: of two concurrent calls for the same slot or the same
    /// name, exactly one succeeds, and a refused creation stores no item.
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

    /// Writes `snapshot` over the live character with its ID (the core columns and `extra`; its item rows replaced by
    /// the snapshot's when it carries them; its item events logged, each once by its key), and stores `version` as
    /// its save version, all in one atomic step, only when `version` is above the stored one: of two saves, the
    /// higher version wins whatever order they land in (plan §9), and a stale save writes none of it. Versions may
    /// skip numbers.
    ///
    /// Fails, writing nothing, with [`SaveCharacterError::Stale`] when the stored version is `version` or higher,
    /// [`SaveCharacterError::UnknownCharacter`] when no live character has the ID, and [`RepoError::Unstorable`] when
    /// a value or the version does not fit its column, an item's number or place is given twice, an item belongs to
    /// another character, or an item is bound to a character that does not exist.
    fn save_character(&self, snapshot: CharacterSnapshot, version: u64) -> RepoFuture<'_, (), SaveCharacterError>;

    /// Writes two snapshots, each as [`Self::save_character`] would, in **one** atomic step (D156: a trade): both or
    /// neither. The rows are locked in ascending character order (two joint saves of the same pair never deadlock);
    /// both versions are checked; every item row either snapshot drops is deleted before any is written, so an item
    /// that moves from one to the other keeps its number; both characters' item and gold events are logged.
    ///
    /// Fails, writing nothing of either, as [`Self::save_character`] does for either part ([`SaveJointError`] names
    /// the part), and with [`RepoError::Unstorable`] when both parts are of one character.
    fn save_characters(&self, parts: [(CharacterSnapshot, u64); 2]) -> RepoFuture<'_, (), SaveJointError>;

    /// Writes `snapshot` as [`Self::save_character`] would, and `write`'s realm rows, in **one** atomic step (D156: a
    /// bazaar listing, a parcel's claim, a family's warehouse): the realm decided and reserved the operation first,
    /// and the character's save makes it real. Fails, writing nothing, as [`Self::save_character`] does, and with
    /// [`RepoError::Unstorable`] when a realm row does not fit (each realm table checks its own version when it has
    /// one).
    fn save_character_with(
        &self,
        snapshot: CharacterSnapshot,
        version: u64,
        write: RealmWrite,
    ) -> RepoFuture<'_, (), SaveCharacterError>;

    /// Puts `characters` in their slots of one account in one atomic step (a fixture, `fixture.apply`), creating the
    /// account first when it is [`ReplaceAccount::New`]: the live character of each listed slot is deleted at `now`
    /// (soft, as [`Self::delete_character`]: its name is free for the replacements), then each character is stored
    /// with save version `save_version` and its items (numbered from the item sequence, logged as created with source
    /// `fixture`). Each character's `account` is set to the account's ID. All of it is stored, or nothing is.
    ///
    /// Fails, writing nothing, with [`ReplaceCharactersError::LoginTaken`] when the new account's login name is taken,
    /// [`ReplaceCharactersError::SlotTwice`] when two characters are for one slot,
    /// [`ReplaceCharactersError::NameTaken`] when a live character that stays has a name, or two characters share
    /// one (without case), [`RepoError::UnknownAccount`] when an existing account does not exist, and
    /// [`RepoError::Unstorable`] when a value or the version does not fit its column.
    fn replace_characters(
        &self,
        account: ReplaceAccount,
        characters: Vec<NewCharacter>,
        save_version: u64,
        now: Timestamp,
    ) -> RepoFuture<'_, Replaced, ReplaceCharactersError>;

    /// How many live (not deleted) characters are saved on each of `maps`: the saved references a content reload's
    /// dry run reports for the maps it removes (`docs/plan/phase-3.md`, "Removed definitions"). Ascending by map, only
    /// the maps with at least one character; a map listed twice is counted once; an empty list reads nothing.
    fn count_on_maps<'a>(&'a self, maps: &'a [MapId]) -> RepoFuture<'a, Vec<(MapId, u64)>>;
}

/// Items beyond a character's own rows: their numbers and the questions an operator asks about them.
pub trait ItemRepository: Send + Sync {
    /// Takes `count` numbers from the item sequence for a shard to give new items (D66), as runs of consecutive
    /// numbers in ascending order: usually one run, more when another reservation took numbers at the same time.
    /// Never the same number twice, in any order of calls; a count of 0 takes none.
    fn reserve_item_ids(&self, count: u32) -> RepoFuture<'_, Vec<IdRun>>;

    /// How many items of live characters are stored for each of `vnums`, and how many are in escrow (a live family's
    /// warehouse, a parcel neither claimed nor deleted of a live receiver: R1-20; a bazaar listing not yet claimed):
    /// the saved instances a content change that removes those definitions leaves inert (D67). Ascending by item, only items with at least one; an item
    /// listed twice is counted once; an empty list reads nothing.
    fn count_by_vnum<'a>(&'a self, vnums: &'a [ItemVnum]) -> RepoFuture<'a, Vec<(ItemVnum, u64)>>;

    /// The item events of an item, oldest first (by the order they were stored).
    fn item_events(&self, item: ItemInstanceId) -> RepoFuture<'_, Vec<StoredItemEvent>>;

    /// The tattoo changes of a character (item events of no item), oldest first (by the order they were stored).
    fn tattoo_events(&self, character: CharacterId) -> RepoFuture<'_, Vec<StoredItemEvent>>;

    /// What an audit of the live character named `name` (without case) checks ([`crate::audit`], D142): its stored
    /// gold and items, its gold log and its item events, each log by key. `None` when no live character has the name.
    /// Read in one snapshot of the store, so a save landing meanwhile is wholly in it or wholly not.
    fn audit<'a>(&'a self, name: &'a str) -> RepoFuture<'a, Option<AuditData>>;

    /// What the realm audit checks ([`crate::audit_realm`], D155): every `sent` and `received` item event, where each
    /// transferred item is stored, and every escrow row. Read in one snapshot of the store.
    fn audit_realm(&self) -> RepoFuture<'_, RealmAuditData>;
}

/// The realm's own rows (D153): what its write-behind writes (non-economic state: relations, notes, later family logs)
/// and what it reads back.
pub trait RealmRepository: Send + Sync {
    /// Writes `write`'s rows in one transaction, without a character's save.
    fn apply_realm(&self, write: RealmWrite) -> RepoFuture<'_, ()>;

    /// The relations of `character`, by related character.
    fn relations(&self, character: CharacterId) -> RepoFuture<'_, Vec<RelationRow>>;

    /// The relations of `character` with each related character's name as it is now (read from `characters` with the
    /// relation, never a copy: D162), by related character; deleted characters left out.
    fn named_relations(&self, character: CharacterId) -> RepoFuture<'_, Vec<NamedRelation>>;

    /// Sends a note (D165, `docs/spec/mail/notes.md`): the receiver found by name without case among the live
    /// characters; refused, writing nothing, when there is none ([`SendNoteError::NotFound`]), it is the sender
    /// ([`SendNoteError::ToSelf`]), it blacklists the sender and `limits` says that blocks notes
    /// ([`SendNoteError::Blacklisted`]), its inbox holds [`NoteLimits::max_inbox`] notes ([`SendNoteError::InboxFull`])
    /// or the sender's outbox [`NoteLimits::max_outbox`] ([`SendNoteError::OutboxFull`]). The note stored, with both
    /// names now.
    fn send_note(&self, note: NewNote, limits: NoteLimits) -> RepoFuture<'_, StoredNote, SendNoteError>;

    /// The notes of `character` it did not delete, received and sent, by date then number, with the names now.
    fn notes(&self, character: CharacterId) -> RepoFuture<'_, Vec<StoredNote>>;

    /// Opens note `id` of `character`'s `list` (one it did not delete): marked opened when it is the receiver's. `None`
    /// when it has no such note.
    fn open_note(&self, character: CharacterId, list: NoteBox, id: u64) -> RepoFuture<'_, Option<StoredNote>>;

    /// Deletes note `id` from `character`'s `list`, stored at once; the row goes when the other side deleted it too.
    /// Whether it had the note.
    fn delete_note(&self, character: CharacterId, list: NoteBox, id: u64) -> RepoFuture<'_, bool>;

    /// The live character named `name` (without case), with its name as stored: a note's or a parcel's receiver,
    /// online or not.
    fn character_by_name<'a>(&'a self, name: &'a str) -> RepoFuture<'a, Option<(CharacterId, String)>>;

    /// The parcels of `character` neither claimed nor deleted, by date then number.
    fn parcels(&self, character: CharacterId) -> RepoFuture<'_, Vec<StoredParcel>>;

    /// Every family not disbanded with its members (each with its character's name, level, hero level, class and
    /// gender now), upgrades, warehouse and newest [`crate::LOADED_LOGS`] history entries of each kind, by number; and
    /// the number the next family takes (above every family stored). Read in one snapshot: the realm's start (D163).
    fn families(&self) -> RepoFuture<'_, LoadedFamilyRows>;
    /// Every bazaar listing (D167), by number, each with its seller's name as it is now (read with the row, never a
    /// copy): what the realm loads at start.
    fn load_bazaar_listings(&self) -> RepoFuture<'_, Vec<LoadedListing>>;
}

/// The account of [`CharacterRepository::replace_characters`].
#[derive(Debug, Clone)]
pub enum ReplaceAccount {
    /// An account that exists.
    Existing(AccountId),
    /// An account to create in the same step.
    New(NewAccount),
}

/// What [`CharacterRepository::replace_characters`] stored.
#[derive(Debug, Clone, PartialEq)]
pub struct Replaced {
    /// The account.
    pub account: AccountId,
    /// The stored characters, in the order given.
    pub characters: Vec<Character>,
}

/// The checks of [`CharacterRepository::replace_characters`] that need no storage, shared by the backends: every
/// value fits its column, no slot or name (without case) is given twice.
pub(crate) fn check_replacements(characters: &[NewCharacter], save_version: u64) -> Result<(), ReplaceCharactersError> {
    if i64::try_from(save_version).is_err() {
        return Err(RepoError::Unstorable {
            column: "characters.save_version",
        }
        .into());
    }
    for (index, character) in characters.iter().enumerate() {
        character.check_storable()?;
        check_binding(character)?;
        let before = characters.get(..index).unwrap_or_default();
        if before.iter().any(|other| other.slot == character.slot) {
            return Err(ReplaceCharactersError::SlotTwice);
        }
        if before.iter().any(|other| other.name.same_as(&character.name)) {
            return Err(ReplaceCharactersError::NameTaken);
        }
    }
    Ok(())
}

/// A new character's items may not be bound to a character yet (no other character's number is known to a fixture or
/// a creation; a binding comes with play).
pub(crate) fn check_binding(character: &NewCharacter) -> Result<(), RepoError> {
    if character.items.iter().any(|item| item.values.bound_to.is_some()) {
        return Err(RepoError::Unstorable {
            column: "items.bound_to",
        });
    }
    Ok(())
}

/// The repositories of one backend, shared.
#[derive(Clone)]
pub struct Repositories {
    /// Accounts and bans.
    pub accounts: Arc<dyn AccountRepository>,
    /// Characters.
    pub characters: Arc<dyn CharacterRepository>,
    /// Item numbers and item questions.
    pub items: Arc<dyn ItemRepository>,
    /// The realm's own rows.
    pub realm: Arc<dyn RealmRepository>,
}

impl Repositories {
    /// The repositories of a backend that implements both. Callers use
    /// [`Database::repositories`](crate::Database::repositories) or
    /// [`MemoryStore::repositories`](crate::MemoryStore::repositories), so nothing outside the crate is generic.
    pub(crate) fn of<B: AccountRepository + CharacterRepository + ItemRepository + RealmRepository + 'static>(
        backend: B,
    ) -> Self {
        let backend = Arc::new(backend);
        Self {
            accounts: backend.clone(),
            characters: backend.clone(),
            items: backend.clone(),
            realm: backend,
        }
    }
}

impl std::fmt::Debug for Repositories {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Repositories")
    }
}
