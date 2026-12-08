//! Persistence: the database layer, migrations and write-behind. The only crate that contains queries.
//!
//! Phase 1 holds accounts, their bans and their characters (`docs/spec/characters/data.md`):
//!
//! - [`AccountRepository`] and [`CharacterRepository`] are the boundary. Callers hold them as `Arc<dyn ...>`
//!   ([`Repositories`]), so nothing outside this crate is generic over a backend.
//! - Two backends implement both: [`Database`] (PostgreSQL through `sqlx`) and [`MemoryStore`] (for the simulator and
//!   fast tests). One test suite runs against both.
//! - [`CredentialHasher`] turns what the client sends for a password into the stored argon2id hash and checks it,
//!   on the blocking pool so the async runtime stays responsive.
//! - [`Database::migrate`] applies the embedded migrations; the server binary calls it at start.
//! - Launcher tokens ([`NewLauncherToken`]) sign a client in without a password (`NoS0577`); only their digest is
//!   stored.
//! - [`StartingValues`] are the values of a new character: content data, with defaults in code for now.
//! - [`CharacterRepository::save_character`] writes what changes in play ([`CharacterSnapshot`]: core columns, `extra`,
//!   item rows and item events, companions' rows) under a save version that must rise with every save, so a late save never overwrites
//!   a newer one (plan §9).
//! - [`ItemRepository`] hands out item numbers in blocks (D66), counts the saved instances of item definitions, and
//!   reads what an audit of a character checks (its gold log and item events against its rows: [`audit`], D142), and
//!   what the realm audit checks (every transfer paired, no item stored twice: [`audit_realm`], D155).
//! - [`CharacterRepository::save_characters`] writes two characters in one transaction (a trade) and
//!   [`CharacterRepository::save_character_with`] a character with realm rows ([`RealmWrite`], D156);
//!   [`RealmRepository`] writes the realm's rows alone (its write-behind).

mod account;
mod bazaar;
mod character;
mod credential;
mod error;
mod family;
mod gold;
mod item;
mod launcher;
mod mail;
mod mate;
mod memory;
mod postgres;
mod realm;
mod repository;
mod starting;
mod time;

pub mod scratch;

pub use account::{
    Account, AccountStatus, BAN_HISTORY, Ban, BanRecord, LoginName, LoginNameError, NewAccount, NewBan, Role,
};
pub use bazaar::{ListingAudit, ListingRow, LoadedListing};
pub use character::{
    CHARACTER_SLOTS, Character, CharacterExtra, CharacterName, CharacterNameError, CharacterOptions, CharacterSnapshot,
    CharacterStats, NewCharacter, Position, SavedLooks, StoredBuff, StoredMedal, StoredQuickSlot, StoredTattoo,
};
pub use credential::{ClientPasswordDigest, CredentialHasher, DigestError, HasherConfig, PasswordHash};
pub use error::{
    CreateAccountError, CreateCharacterError, CredentialError, DatabaseError, ReplaceCharactersError, RepoError,
    SaveCharacterError, SaveJointError,
};
pub use family::{
    FamilyWriteRow, LOADED_LOGS, LoadedFamilyRow, LoadedFamilyRows, StoredFamily, StoredFamilyLog, StoredFamilyMember,
    StoredFamilyRights, StoredStashItem, StoredStashLog, snapshot_json, snapshot_of,
};
pub use gold::{AuditData, AuditReport, Mismatch, NewGoldEvent, audit};
pub use item::{
    IdRun, ItemEventKind, ItemLines, ItemPlace, ItemValues, NewItem, NewItemEvent, POCKET_SLOTS, StoredBonus,
    StoredItem, StoredItemEvent, StoredOptionLine, StoredPartner, StoredPartnerSkill, StoredRuneLine, StoredRunes,
    StoredShell, StoredShellGrade, StoredShellLine, StoredSpecialist,
};
pub use launcher::{LauncherCodeDigest, NewLauncherToken};
pub use mail::{
    GIFT_NORMAL, NewNote, NoteBox, NoteLimits, NoteLook, ParcelItem, SendNoteError, StoredNote, StoredParcel,
};
pub use mate::{MATE_NAME_MAX, MateKind, StoredMate};
pub use memory::MemoryStore;
pub use postgres::{Database, DatabaseConfig};
pub use realm::{
    EscrowRow, NamedRelation, RealmAuditData, RealmAuditReport, RealmMismatch, RealmWrite, RelationRow, TransferEvent,
    audit_realm,
};
pub use repository::{
    AccountRepository, CharacterAccount, CharacterRepository, ItemRepository, RealmRepository, ReplaceAccount,
    Replaced, RepoFuture, Repositories,
};
pub use starting::StartingValues;
pub use time::Timestamp;
