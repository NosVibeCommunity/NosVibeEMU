//! [`MemoryStore`]: the in-memory backend, for the simulator and fast tests.
//!
//! It keeps the same rules as the PostgreSQL schema (unique names without case among live characters, one live
//! character per slot, soft deletion, foreign keys to accounts and characters, one item per number and per place,
//! one item event per key), checked under one lock, so every call is atomic. Item numbers count from 1. The shared
//! test suite holds both backends to the same results.

use crate::account::{Account, BAN_HISTORY, Ban, BanRecord, LoginName, NewAccount, NewBan, Role};
use crate::bazaar::{ListingAudit, ListingRow, LoadedListing};
use crate::character::{Character, CharacterSnapshot, NewCharacter};
use crate::error::{
    CreateAccountError, CreateCharacterError, ReplaceCharactersError, RepoError, SaveCharacterError, SaveJointError,
};
use crate::family::{
    FamilyWriteRow, LOADED_LOGS, LoadedFamilyRow, LoadedFamilyRows, StoredFamily, StoredFamilyLog, StoredFamilyMember,
    StoredStashItem, StoredStashLog, escrow_row,
};
use crate::gold::{AuditData, NewGoldEvent};
use crate::item::{IdRun, ItemEventKind, NewItemEvent, StoredItem, StoredItemEvent};
use crate::launcher::{LauncherCodeDigest, NewLauncherToken, StoredLauncherToken};
use crate::mail::{NewNote, NoteBox, NoteLimits, SendNoteError, StoredNote, StoredParcel};
use crate::mate::StoredMate;
use crate::realm::{EscrowRow, NamedRelation, RealmAuditData, RealmWrite, RelationRow, TransferEvent};
use crate::repository::{
    AccountRepository, CharacterAccount, CharacterRepository, ItemRepository, RealmRepository, ReplaceAccount,
    Replaced, RepoFuture, Repositories, check_binding, check_replacements,
};
use crate::time::Timestamp;
use ids::{AccountId, CharacterId, CharacterSlot, FamilyId, ItemInstanceId, ItemVnum, MapId};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::{Mutex, MutexGuard, PoisonError};

mod mail;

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
    /// Indexed by `CharacterId - 1`; deleted characters stay, as rows do. Their `items` are always empty here: items
    /// are in `items`.
    characters: Vec<StoredCharacter>,
    launcher_tokens: Vec<StoredLauncherToken>,
    /// Every item, by number, with its owner.
    items: BTreeMap<ItemInstanceId, (CharacterId, StoredItem)>,
    /// The item sequence's next number.
    next_item: u64,
    /// Every item event, in the order stored.
    events: Vec<StoredItemEvent>,
    /// The events' keys: (character, save version, order).
    event_keys: BTreeSet<(CharacterId, u64, u32)>,
    /// Every companion, by character then kind and slot (the `mates` rows).
    mates: BTreeMap<CharacterId, Vec<StoredMate>>,
    /// Every gold event, by character and key (`gold_events`, one per key).
    gold_events: BTreeMap<(CharacterId, (u64, u32)), NewGoldEvent>,
    /// Every relation, by character and related character (`character_relations`), its code.
    relations: BTreeMap<(CharacterId, CharacterId), i16>,
    /// The notes and parcels (migration 0009).
    mail: mail::Mail,
    /// Every family (`families` and the tables that hang from it), by number; a disbanded one keeps its entry.
    families: BTreeMap<FamilyId, MemoryFamily>,
    /// The bazaar's listings (migration 0010), by number.
    listings: BTreeMap<u64, ListingRow>,
}

/// A family's rows in memory: its `families` row with its upgrades and members, its warehouse, its histories, when it
/// was disbanded.
#[derive(Debug)]
struct MemoryFamily {
    family: StoredFamily,
    stash: BTreeMap<u16, StoredStashItem>,
    logs: Vec<StoredFamilyLog>,
    stash_logs: Vec<StoredStashLog>,
    deleted: bool,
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

    /// Whether a character with this ID was ever stored (deleted ones too, as a foreign key sees them).
    fn has_character(&self, id: CharacterId) -> bool {
        usize::try_from(id.get())
            .ok()
            .and_then(|n| n.checked_sub(1))
            .is_some_and(|index| index < self.characters.len())
    }

    /// A character with its items: every item, or only the worn ones.
    fn with_items(&self, character: &Character, worn_only: bool) -> Character {
        let mut items: Vec<StoredItem> = self
            .items
            .values()
            .filter(|(owner, item)| *owner == character.id && (!worn_only || item.place.is_worn()))
            .map(|(_, item)| item.clone())
            .collect();
        items.sort_by_key(|item| item.place);
        Character {
            items,
            ..character.clone()
        }
    }

    /// The next number of the item sequence.
    fn next_item_id(&mut self) -> ItemInstanceId {
        self.next_item = self.next_item.max(1);
        let id = ItemInstanceId::new(self.next_item);
        self.next_item += 1;
        id
    }

    /// Stores a new character (checked) under the next ID, its items numbered from the sequence and logged as created
    /// by `source`.
    fn store_new(&mut self, character: NewCharacter, save_version: u64, source: &str, now: Timestamp) -> Character {
        let id = CharacterId::new(next_id(self.characters.len()));
        let ids: Vec<ItemInstanceId> = character.items.iter().map(|_| self.next_item_id()).collect();
        // Logged in the order given, as numbered.
        for (seq, (item, &item_id)) in (0u32..).zip(character.items.iter().zip(&ids)) {
            self.log(
                id,
                NewItemEvent {
                    key: (0, seq),
                    at: now,
                    kind: ItemEventKind::Created,
                    item: Some(item_id),
                    vnum: item.values.vnum,
                    amount: item.values.amount,
                    source: source.to_owned(),
                    detail: None,
                },
            );
        }
        let mut created = character.into_character(id, &ids);
        created.save_version = save_version;
        for item in &created.items {
            self.items.insert(item.id, (id, item.clone()));
        }
        self.characters.push(StoredCharacter {
            character: Character {
                items: Vec::new(),
                ..created.clone()
            },
            deleted_at: None,
        });
        created
    }

    /// Every check of a save before any change ([`CharacterRepository::save_character`]): the values fit, the version is
    /// above the stored one, the character is live, no item belongs to another character (but those in `released`,
    /// which a joint save's other part drops), every binding names a character.
    fn check_save(
        &self,
        snapshot: &CharacterSnapshot,
        version: u64,
        released: &BTreeSet<ItemInstanceId>,
    ) -> Result<(), SaveCharacterError> {
        snapshot.check_storable()?;
        if i64::try_from(version).is_err() {
            return Err(RepoError::Unstorable {
                column: "characters.save_version",
            }
            .into());
        }
        let id = snapshot.id;
        let stored = self.live_character(id).ok_or(SaveCharacterError::UnknownCharacter)?;
        if version <= stored.save_version {
            return Err(SaveCharacterError::Stale);
        }
        if let Some(items) = &snapshot.items {
            let foreign = items.iter().any(|item| {
                self.items
                    .get(&item.id)
                    .is_some_and(|(owner, _)| *owner != id && !released.contains(&item.id))
            });
            if foreign {
                return Err(RepoError::Unstorable { column: "items.id" }.into());
            }
            let unbound = items
                .iter()
                .filter_map(|item| item.values.bound_to)
                .any(|to| !self.has_character(to));
            if unbound {
                return Err(RepoError::Unstorable {
                    column: "items.bound_to",
                }
                .into());
            }
        }
        Ok(())
    }

    /// Deletes the item rows of `owner` not among `kept`, when its snapshot carries items.
    fn drop_items(&mut self, owner: CharacterId, kept: &BTreeSet<ItemInstanceId>, carried: bool) {
        if carried {
            self.items.retain(|id, (o, _)| *o != owner || kept.contains(id));
        }
    }

    /// Writes a checked save ([`State::check_save`]).
    fn apply_save(&mut self, snapshot: CharacterSnapshot, version: u64) {
        let id = snapshot.id;
        let CharacterSnapshot {
            stats,
            items,
            events,
            gold_events,
            mates,
            looks,
            ..
        } = snapshot;
        if let Some(mut mates) = mates {
            mates.sort_by_key(|mate| (mate.kind, mate.slot));
            self.mates.insert(id, mates);
        }
        if let Some(stored) = self.live_character_mut(id) {
            stored.stats = stats;
            stored.save_version = version;
            if let Some(looks) = looks {
                stored.class = looks.class;
                stored.gender = looks.gender;
                stored.hair_style = looks.hair_style;
                stored.hair_color = looks.hair_color;
            }
        }
        if let Some(items) = items {
            self.items.retain(|_, (owner, _)| *owner != id);
            for item in items {
                self.items.insert(item.id, (id, item));
            }
        }
        for event in events {
            self.log(id, event);
        }
        for event in gold_events {
            self.gold_events.entry((id, event.key)).or_insert(event);
        }
    }

    /// Checks a realm write's rows against the store (its foreign keys).
    fn check_realm(&self, write: &RealmWrite) -> Result<(), RepoError> {
        write.check_storable()?;
        self.check_mail(write)?;
        let version = || RepoError::Unstorable {
            column: "bazaar_listings.version",
        };
        match write {
            RealmWrite::None
            | RealmWrite::MailParcelCreate(_)
            | RealmWrite::MailParcelClaim { .. }
            | RealmWrite::MailParcelDelete { .. } => Ok(()),
            RealmWrite::Family(write) => self.check_family(write),
            RealmWrite::BazaarList(row) => {
                if !self.has_character(row.seller) {
                    return Err(RepoError::Unstorable {
                        column: "bazaar_listings.seller_id",
                    });
                }
                if self.listings.contains_key(&row.id) {
                    return Err(RepoError::Unstorable {
                        column: "bazaar_listings.id",
                    });
                }
                if self.listings.values().any(|other| other.item_id == row.item_id) {
                    return Err(RepoError::Unstorable {
                        column: "bazaar_listings.item_id",
                    });
                }
                Ok(())
            }
            RealmWrite::BazaarBuy {
                listing,
                version: at,
                amount,
                ..
            } => match self.listings.get(listing) {
                Some(row)
                    if row.version == *at && u32::from(row.sold) + u32::from(*amount) <= u32::from(row.amount) =>
                {
                    Ok(())
                }
                _ => Err(version()),
            },
            RealmWrite::BazaarClaim {
                listing,
                seller,
                version: at,
            } => match self.listings.get(listing) {
                Some(row) if row.seller == *seller && row.version == *at => Ok(()),
                _ => Err(version()),
            },
            RealmWrite::BazaarMod {
                listing,
                seller,
                version: at,
                ..
            } => match self.listings.get(listing) {
                Some(row) if row.seller == *seller && row.version == *at && row.sold == 0 => Ok(()),
                _ => Err(version()),
            },
            RealmWrite::Relations(rows) => {
                if rows
                    .iter()
                    .any(|row| !self.has_character(row.character) || !self.has_character(row.related))
                {
                    return Err(RepoError::Unstorable {
                        column: "character_relations.character_id",
                    });
                }
                Ok(())
            }
        }
    }

    /// The family rows of a write fit the store: the families' keys and versions, the members' characters, one
    /// family per character, one live family per name (without case), one slot per warehouse item number.
    fn check_family(&self, write: &FamilyWriteRow) -> Result<(), RepoError> {
        let live = |id: FamilyId| self.families.get(&id).filter(|f| !f.deleted);
        let version = |id: FamilyId, version: u64| {
            live(id)
                .filter(|f| f.family.version == version)
                .map(|_| ())
                .ok_or(RepoError::Unstorable {
                    column: "families.version",
                })
        };
        let member_ok = |family: FamilyId, character: CharacterId| {
            if !self.has_character(character) {
                return Err(RepoError::Unstorable {
                    column: "family_members.character_id",
                });
            }
            let elsewhere = self
                .families
                .values()
                .any(|f| f.family.id != family && f.family.members.iter().any(|m| m.character == character));
            if elsewhere {
                return Err(RepoError::Unstorable {
                    column: "family_members.character_id",
                });
            }
            Ok(())
        };
        // At most one head per family after each row, in order (`family_members_head_uniq`).
        let heads_ok = |family: FamilyId, rows: &[StoredFamilyMember]| {
            let mut members: Vec<(CharacterId, i16)> = live(family)
                .map(|f| f.family.members.iter().map(|m| (m.character, m.authority)).collect())
                .unwrap_or_default();
            for row in rows {
                members.retain(|(c, _)| *c != row.character);
                members.push((row.character, row.authority));
                if members.iter().filter(|(_, authority)| *authority == 0).count() > 1 {
                    return Err(RepoError::Unstorable {
                        column: "family_members.authority",
                    });
                }
            }
            Ok(())
        };
        match write {
            FamilyWriteRow::Create(family) => {
                if family.members.iter().filter(|m| m.authority == 0).count() > 1 {
                    return Err(RepoError::Unstorable {
                        column: "family_members.authority",
                    });
                }
                if self.families.contains_key(&family.id) {
                    return Err(RepoError::Unstorable { column: "families.id" });
                }
                let taken = self
                    .families
                    .values()
                    .any(|f| !f.deleted && f.family.name.eq_ignore_ascii_case(&family.name));
                if taken {
                    return Err(RepoError::Unstorable {
                        column: "families.name",
                    });
                }
                for member in &family.members {
                    member_ok(family.id, member.character)?;
                }
                Ok(())
            }
            FamilyWriteRow::Upgrade {
                family,
                version: expected,
                vnum,
            } => {
                version(*family, *expected)?;
                if live(*family).is_some_and(|f| f.family.upgrades.contains(vnum)) {
                    return Err(RepoError::Unstorable {
                        column: "family_upgrades.vnum",
                    });
                }
                Ok(())
            }
            FamilyWriteRow::Stash {
                family,
                version: expected,
                slots,
                ..
            } => {
                version(*family, *expected)?;
                let touched: BTreeSet<(FamilyId, u16)> = slots.iter().map(|(slot, _)| (*family, *slot)).collect();
                for item in slots.iter().filter_map(|(_, item)| item.as_ref()) {
                    let elsewhere = self.families.iter().any(|(&id, f)| {
                        f.stash
                            .iter()
                            .any(|(&slot, other)| other.item.id == item.item.id && !touched.contains(&(id, slot)))
                    });
                    let twice = slots
                        .iter()
                        .filter(|(_, other)| other.as_ref().is_some_and(|o| o.item.id == item.item.id))
                        .count()
                        > 1;
                    if elsewhere || twice {
                        return Err(RepoError::Unstorable {
                            column: "family_warehouse_items.item_id",
                        });
                    }
                }
                Ok(())
            }
            FamilyWriteRow::Member {
                family,
                character,
                member: Some(member),
            } => {
                if live(*family).is_none() {
                    return Err(RepoError::Unstorable {
                        column: "family_members.family_id",
                    });
                }
                member_ok(*family, *character)?;
                heads_ok(*family, core::slice::from_ref(member))
            }
            FamilyWriteRow::Members { family, members } => {
                if live(*family).is_none() {
                    return Err(RepoError::Unstorable {
                        column: "family_members.family_id",
                    });
                }
                for member in members {
                    member_ok(*family, member.character)?;
                }
                heads_ok(*family, members)
            }
            FamilyWriteRow::Family { .. }
            | FamilyWriteRow::Member { member: None, .. }
            | FamilyWriteRow::Log { .. }
            | FamilyWriteRow::Disband { .. } => Ok(()),
        }
    }

    /// Writes a checked family write.
    fn apply_family(&mut self, write: FamilyWriteRow) {
        match write {
            FamilyWriteRow::Create(family) => {
                self.families.insert(
                    family.id,
                    MemoryFamily {
                        family,
                        stash: BTreeMap::new(),
                        logs: Vec::new(),
                        stash_logs: Vec::new(),
                        deleted: false,
                    },
                );
            }
            FamilyWriteRow::Upgrade { family, vnum, .. } => {
                if let Some(f) = self.families.get_mut(&family) {
                    f.family.version += 1;
                    f.family.upgrades.push(vnum);
                    f.family.upgrades.sort_unstable();
                }
            }
            FamilyWriteRow::Stash {
                family,
                slots,
                log,
                max_logs,
                ..
            } => {
                if let Some(f) = self.families.get_mut(&family) {
                    f.family.version += 1;
                    for (slot, _) in &slots {
                        f.stash.remove(slot);
                    }
                    for (slot, item) in slots {
                        if let Some(item) = item {
                            f.stash.insert(slot, item);
                        }
                    }
                    if let Some(log) = log {
                        f.stash_logs.push(log);
                        let keep = usize::from(max_logs.max(1));
                        let over = f.stash_logs.len().saturating_sub(keep);
                        f.stash_logs.drain(..over);
                    }
                }
            }
            FamilyWriteRow::Family {
                family,
                level,
                experience,
                faction,
                head_gender,
                notice,
                rights,
            } => {
                if let Some(f) = self.families.get_mut(&family).filter(|f| !f.deleted) {
                    f.family.level = level;
                    f.family.experience = experience;
                    f.family.faction = faction;
                    f.family.head_gender = head_gender;
                    f.family.notice = notice;
                    f.family.rights = rights;
                }
            }
            FamilyWriteRow::Member {
                family,
                character,
                member,
            } => {
                if let Some(f) = self.families.get_mut(&family) {
                    f.family.members.retain(|m| m.character != character);
                    if let Some(member) = member {
                        f.family.members.push(member);
                        f.family.members.sort_by_key(|m| m.character);
                    }
                }
            }
            FamilyWriteRow::Members { family, members } => {
                if let Some(f) = self.families.get_mut(&family) {
                    for member in members {
                        f.family.members.retain(|m| m.character != member.character);
                        f.family.members.push(member);
                    }
                    f.family.members.sort_by_key(|m| m.character);
                }
            }
            FamilyWriteRow::Log { family, log, max_logs } => {
                if let Some(f) = self.families.get_mut(&family) {
                    f.logs.push(log);
                    let keep = usize::from(max_logs.max(1));
                    let over = f.logs.len().saturating_sub(keep);
                    f.logs.drain(..over);
                }
            }
            FamilyWriteRow::Disband { family, .. } => {
                if let Some(f) = self.families.get_mut(&family) {
                    f.deleted = true;
                    f.family.members.clear();
                }
            }
        }
    }

    /// Writes a checked realm write ([`State::check_realm`]).
    fn apply_realm(&mut self, write: RealmWrite) {
        match write {
            RealmWrite::None => {}
            write @ (RealmWrite::MailParcelCreate(_)
            | RealmWrite::MailParcelClaim { .. }
            | RealmWrite::MailParcelDelete { .. }) => self.apply_mail(write),
            RealmWrite::Family(write) => self.apply_family(write),
            RealmWrite::BazaarList(row) => {
                self.listings.insert(row.id, *row);
            }
            RealmWrite::BazaarBuy {
                listing, amount, gold, ..
            } => {
                if let Some(row) = self.listings.get_mut(&listing) {
                    row.sold += amount;
                    row.gold_held += gold;
                    row.version += 1;
                }
            }
            RealmWrite::BazaarClaim { listing, .. } => {
                self.listings.remove(&listing);
            }
            RealmWrite::BazaarMod { listing, price, .. } => {
                if let Some(row) = self.listings.get_mut(&listing) {
                    row.price = price;
                    row.version += 1;
                }
            }
            RealmWrite::Relations(rows) => {
                for row in rows {
                    match row.relation {
                        Some(relation) => {
                            self.relations.insert((row.character, row.related), relation);
                        }
                        None => {
                            self.relations.remove(&(row.character, row.related));
                        }
                    }
                }
            }
        }
    }

    /// A live character.
    fn live_character(&self, id: CharacterId) -> Option<&Character> {
        let index = usize::try_from(id.get().checked_sub(1)?).ok()?;
        let stored = self.characters.get(index)?;
        stored.deleted_at.is_none().then_some(&stored.character)
    }

    /// Logs an event unless one with its key is stored.
    fn log(&mut self, character: CharacterId, event: NewItemEvent) {
        if self.event_keys.insert((character, event.key.0, event.key.1)) {
            self.events.push(StoredItemEvent { character, event });
        }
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

    fn bans(&self, account: AccountId) -> RepoFuture<'_, Vec<BanRecord>> {
        let state = self.state();
        // Newest first: by start, then the later added (the row's number) first.
        let mut found: Vec<(usize, &StoredBan)> = state
            .bans
            .iter()
            .enumerate()
            .filter(|(_, b)| b.ban.account == account)
            .collect();
        found.sort_by(|(a_index, a), (b_index, b)| b.ban.starts_at.cmp(&a.ban.starts_at).then(b_index.cmp(a_index)));
        let records = found
            .into_iter()
            .take(BAN_HISTORY)
            .map(|(_, b)| BanRecord {
                ban: b.ban.clone(),
                lifted: b.lifted.clone(),
            })
            .collect();
        ready(Ok(records))
    }

    fn set_role(&self, account: AccountId, role: Role) -> RepoFuture<'_, ()> {
        let mut state = self.state();
        let Some(index) = account.get().checked_sub(1).and_then(|i| usize::try_from(i).ok()) else {
            return ready(Err(RepoError::UnknownAccount));
        };
        match state.accounts.get_mut(index) {
            Some(stored) => {
                stored.role = role;
                ready(Ok(()))
            }
            None => ready(Err(RepoError::UnknownAccount)),
        }
    }

    fn account_of_character<'a>(&'a self, name: &'a str) -> RepoFuture<'a, Option<CharacterAccount>> {
        let state = self.state();
        let found = state
            .live_characters()
            .find(|c| c.name.as_str().eq_ignore_ascii_case(name))
            .and_then(|c| {
                let account = state.account(c.account)?;
                Some(CharacterAccount {
                    account: account.id,
                    role: account.role,
                    character: c.id,
                    name: c.name.as_str().to_owned(),
                })
            });
        ready(Ok(found))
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
            .map(|c| state.with_items(c, true))
            .collect();
        list.sort_by_key(|c| c.slot);
        ready(Ok(list))
    }

    fn character_in_slot(&self, account: AccountId, slot: CharacterSlot) -> RepoFuture<'_, Option<Character>> {
        let state = self.state();
        ready(Ok(state.live_in_slot(account, slot).map(|c| Character {
            mates: state.mates.get(&c.id).cloned().unwrap_or_default(),
            ..state.with_items(c, false)
        })))
    }

    fn create_character(&self, character: NewCharacter) -> RepoFuture<'_, Character, CreateCharacterError> {
        if let Err(e) = character.check_storable().and_then(|()| check_binding(&character)) {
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
        ready(Ok(state.store_new(character, 0, "start", Timestamp::now())))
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
        // The deletion takes a save version of its own (a later save is refused anyway): its parcels' events.
        let deleted = found.map(|c| {
            c.deleted_at = Some(now);
            c.character.save_version += 1;
            (c.character.id, c.character.save_version)
        });
        if let Some((id, version)) = deleted {
            state.delete_parcels_of(id, version, now);
        }
        ready(Ok(deleted.map(|(id, _)| id)))
    }

    fn save_character(&self, snapshot: CharacterSnapshot, version: u64) -> RepoFuture<'_, (), SaveCharacterError> {
        let mut state = self.state();
        // Every check before the first change, under the one lock: the save is atomic, and two saves carrying the same
        // new number run one after the other, so the second finds the first's row and is refused.
        if let Err(e) = state.check_save(&snapshot, version, &BTreeSet::new()) {
            return ready(Err(e));
        }
        state.apply_save(snapshot, version);
        ready(Ok(()))
    }

    fn save_characters(&self, parts: [(CharacterSnapshot, u64); 2]) -> RepoFuture<'_, (), SaveJointError> {
        let mut state = self.state();
        let [(a, a_version), (b, b_version)] = parts;
        if a.id == b.id {
            return ready(Err(RepoError::Unstorable {
                column: "characters.id",
            }
            .into()));
        }
        // The items each part drops are free for the other (all deletes before any write): a traded item keeps its
        // number. An item in both snapshots is a bug.
        let ids = |snapshot: &CharacterSnapshot| -> BTreeSet<ItemInstanceId> {
            snapshot.items.iter().flatten().map(|item| item.id).collect()
        };
        let (a_ids, b_ids) = (ids(&a), ids(&b));
        if a_ids.intersection(&b_ids).next().is_some() {
            return ready(Err(RepoError::Unstorable { column: "items.id" }.into()));
        }
        let dropped = |owner: CharacterId, snapshot: &CharacterSnapshot, kept: &BTreeSet<ItemInstanceId>| {
            if snapshot.items.is_none() {
                return BTreeSet::new();
            }
            state
                .items
                .iter()
                .filter(|(id, (o, _))| *o == owner && !kept.contains(id))
                .map(|(&id, _)| id)
                .collect::<BTreeSet<_>>()
        };
        let (a_drops, b_drops) = (dropped(a.id, &a, &a_ids), dropped(b.id, &b, &b_ids));
        for (part, (snapshot, version, released)) in [(&a, a_version, &b_drops), (&b, b_version, &a_drops)]
            .into_iter()
            .enumerate()
        {
            if let Err(e) = state.check_save(snapshot, version, released) {
                return ready(Err(SaveJointError::of_part(part, e)));
            }
        }
        // `b` first: an item `a` takes from `b` must not be dropped by `b`'s write after `a` wrote it (the map is keyed
        // by the item's number, so either order holds; this one deletes before it writes, as the database does).
        state.drop_items(b.id, &b_ids, b.items.is_some());
        state.drop_items(a.id, &a_ids, a.items.is_some());
        state.apply_save(a, a_version);
        state.apply_save(b, b_version);
        ready(Ok(()))
    }

    fn save_character_with(
        &self,
        snapshot: CharacterSnapshot,
        version: u64,
        write: RealmWrite,
    ) -> RepoFuture<'_, (), SaveCharacterError> {
        let mut state = self.state();
        if let Err(e) = write.check_storable().and_then(|()| write.check_actor(snapshot.id)) {
            return ready(Err(e.into()));
        }
        if let Err(e) = state.check_save(&snapshot, version, &BTreeSet::new()) {
            return ready(Err(e));
        }
        if let Err(e) = state.check_realm(&write) {
            return ready(Err(e.into()));
        }
        state.apply_save(snapshot, version);
        state.apply_realm(write);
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
            stored.push(state.store_new(character, save_version, "fixture", now));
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

impl ItemRepository for MemoryStore {
    fn reserve_item_ids(&self, count: u32) -> RepoFuture<'_, Vec<IdRun>> {
        if count == 0 {
            return ready(Ok(Vec::new()));
        }
        let mut state = self.state();
        let first = state.next_item_id();
        state.next_item += u64::from(count - 1);
        ready(Ok(vec![IdRun { first, count }]))
    }

    fn count_by_vnum<'a>(&'a self, vnums: &'a [ItemVnum]) -> RepoFuture<'a, Vec<(ItemVnum, u64)>> {
        let mut counts: BTreeMap<ItemVnum, u64> = BTreeMap::new();
        if !vnums.is_empty() {
            let state = self.state();
            let live: BTreeSet<CharacterId> = state.live_characters().map(|c| c.id).collect();
            for (owner, item) in state.items.values() {
                if live.contains(owner) && vnums.contains(&item.values.vnum) {
                    *counts.entry(item.values.vnum).or_default() += 1;
                }
            }
            // Items in escrow count too (R1-20): a live family's warehouse, a parcel not yet claimed nor deleted of a
            // live receiver, a bazaar listing (any seller's: the realm loads it, a buyer can still take its item).
            let escrowed = state
                .families
                .values()
                .filter(|f| !f.deleted)
                .flat_map(|f| f.stash.values().map(|item| item.item.values.vnum))
                .chain(
                    state
                        .mail
                        .active_parcels()
                        .filter(|parcel| live.contains(&parcel.receiver))
                        .map(|parcel| parcel.item.values.vnum),
                )
                .chain(state.listings.values().map(|row| row.item.vnum));
            for vnum in escrowed {
                if vnums.contains(&vnum) {
                    *counts.entry(vnum).or_default() += 1;
                }
            }
        }
        ready(Ok(counts.into_iter().collect()))
    }

    fn item_events(&self, item: ItemInstanceId) -> RepoFuture<'_, Vec<StoredItemEvent>> {
        let state = self.state();
        let found = state
            .events
            .iter()
            .filter(|e| e.event.item == Some(item))
            .cloned()
            .collect();
        ready(Ok(found))
    }

    fn audit<'a>(&'a self, name: &'a str) -> RepoFuture<'a, Option<AuditData>> {
        let state = self.state();
        let Some(character) = state
            .live_characters()
            .find(|c| c.name.as_str().eq_ignore_ascii_case(name))
        else {
            return ready(Ok(None));
        };
        let id = character.id;
        let mut item_events: Vec<NewItemEvent> = state
            .events
            .iter()
            .filter(|e| e.character == id)
            .map(|e| e.event.clone())
            .collect();
        item_events.sort_by_key(|event| event.key);
        let data = AuditData {
            character: id,
            name: character.name.as_str().to_owned(),
            gold: character.stats.gold,
            items: state
                .items
                .values()
                .filter(|(owner, _)| *owner == id)
                .map(|(_, item)| item.clone())
                .collect(),
            gold_events: state
                .gold_events
                .range((id, (0, 0))..=(id, (u64::MAX, u32::MAX)))
                .map(|(_, event)| event.clone())
                .collect(),
            item_events,
        };
        ready(Ok(Some(data)))
    }

    fn audit_realm(&self) -> RepoFuture<'_, RealmAuditData> {
        let state = self.state();
        let mut transfers: Vec<TransferEvent> = state
            .events
            .iter()
            .filter_map(|stored| {
                let event = &stored.event;
                let received = match event.kind {
                    ItemEventKind::Sent => false,
                    ItemEventKind::Received => true,
                    _ => return None,
                };
                Some(TransferEvent {
                    character: stored.character,
                    item: event.item?,
                    received,
                    key: event.key,
                    reference: TransferEvent::reference_of(event.detail.as_deref()),
                })
            })
            .collect();
        transfers.sort_by_key(|event| (event.item, event.key, event.character));
        let mut stored: Vec<(ItemInstanceId, CharacterId)> = transfers
            .iter()
            .filter_map(|event| state.items.get(&event.item).map(|(owner, _)| (event.item, *owner)))
            .collect();
        let mut escrow = state.mail_escrow();
        // The family warehouse's items are in escrow too (task 8.5).
        escrow.extend(
            state
                .families
                .values()
                .flat_map(|f| f.stash.values())
                .map(|item| escrow_row(item.item.id, item.reference)),
        );
        // And the bazaar's listings (task 8.8).
        escrow.extend(state.listings.values().map(|row| EscrowRow {
            table: "bazaar_listings",
            item: row.item_id,
            reference: Some(row.id.to_string()),
        }));
        // The items held in escrow too, wherever stored: an item both stored and in escrow is a duplicate.
        stored.extend(
            escrow
                .iter()
                .filter_map(|row| state.items.get(&row.item).map(|(owner, _)| (row.item, *owner))),
        );
        stored.sort_unstable();
        stored.dedup();
        let listings = state
            .listings
            .values()
            .map(|row| ListingAudit {
                id: row.id,
                item: row.item_id,
                price: row.price,
                sold: row.sold,
                gold_held: row.gold_held,
            })
            .collect();
        ready(Ok(RealmAuditData {
            transfers,
            stored,
            escrow,
            listings,
        }))
    }

    fn tattoo_events(&self, character: CharacterId) -> RepoFuture<'_, Vec<StoredItemEvent>> {
        let state = self.state();
        let found = state
            .events
            .iter()
            .filter(|e| e.character == character && e.event.kind == ItemEventKind::Tattoo)
            .cloned()
            .collect();
        ready(Ok(found))
    }
}

impl RealmRepository for MemoryStore {
    fn apply_realm(&self, write: RealmWrite) -> RepoFuture<'_, ()> {
        let mut state = self.state();
        if let Err(e) = state.check_realm(&write) {
            return ready(Err(e));
        }
        state.apply_realm(write);
        ready(Ok(()))
    }

    fn relations(&self, character: CharacterId) -> RepoFuture<'_, Vec<RelationRow>> {
        let state = self.state();
        let rows = state
            .relations
            .range((character, CharacterId::new(0))..=(character, CharacterId::new(u64::MAX)))
            .map(|(&(character, related), &relation)| RelationRow {
                character,
                related,
                relation: Some(relation),
            })
            .collect();
        ready(Ok(rows))
    }

    fn named_relations(&self, character: CharacterId) -> RepoFuture<'_, Vec<NamedRelation>> {
        let state = self.state();
        let rows = state
            .relations
            .range((character, CharacterId::new(0))..=(character, CharacterId::new(u64::MAX)))
            .filter_map(|(&(_, related), &relation)| {
                let stored = state
                    .characters
                    .iter()
                    .find(|stored| stored.character.id == related && stored.deleted_at.is_none())?;
                Some(NamedRelation {
                    related,
                    relation,
                    name: stored.character.name.as_str().to_owned(),
                })
            })
            .collect();
        ready(Ok(rows))
    }
    fn send_note(&self, note: NewNote, limits: NoteLimits) -> RepoFuture<'_, StoredNote, SendNoteError> {
        ready(self.state().send_note(note, limits))
    }

    fn notes(&self, character: CharacterId) -> RepoFuture<'_, Vec<StoredNote>> {
        ready(Ok(self.state().notes(character)))
    }

    fn open_note(&self, character: CharacterId, list: NoteBox, id: u64) -> RepoFuture<'_, Option<StoredNote>> {
        ready(Ok(self.state().open_note(character, list, id)))
    }

    fn delete_note(&self, character: CharacterId, list: NoteBox, id: u64) -> RepoFuture<'_, bool> {
        ready(Ok(self.state().delete_note(character, list, id)))
    }

    fn character_by_name<'a>(&'a self, name: &'a str) -> RepoFuture<'a, Option<(CharacterId, String)>> {
        let state = self.state();
        let found = state
            .live_characters()
            .find(|c| c.name.as_str().eq_ignore_ascii_case(name))
            .map(|c| (c.id, c.name.as_str().to_owned()));
        ready(Ok(found))
    }

    fn parcels(&self, character: CharacterId) -> RepoFuture<'_, Vec<StoredParcel>> {
        ready(Ok(self.state().parcels(character)))
    }

    fn families(&self) -> RepoFuture<'_, LoadedFamilyRows> {
        let state = self.state();
        let keep = usize::try_from(LOADED_LOGS).unwrap_or(usize::MAX);
        let families = state
            .families
            .values()
            .filter(|f| !f.deleted)
            .map(|f| {
                let mut family = f.family.clone();
                // The characters' names and levels now, deleted characters left out (the database's join).
                family.members = family
                    .members
                    .into_iter()
                    .filter_map(|mut m| {
                        let c = state.live_character(m.character)?;
                        m.name = c.name.as_str().to_owned();
                        m.level = c.stats.level;
                        m.hero_level = c.stats.hero_level;
                        m.class = c.class.code();
                        m.gender = c.gender.code();
                        Some(m)
                    })
                    .collect();
                LoadedFamilyRow {
                    family,
                    stash: f.stash.values().cloned().collect(),
                    logs: f.logs[f.logs.len().saturating_sub(keep)..].to_vec(),
                    stash_logs: f.stash_logs[f.stash_logs.len().saturating_sub(keep)..].to_vec(),
                }
            })
            .collect();
        let next_id = state.families.keys().next_back().map_or(0, |id| id.get()) + 1;
        ready(Ok(LoadedFamilyRows { families, next_id }))
    }

    fn load_bazaar_listings(&self) -> RepoFuture<'_, Vec<LoadedListing>> {
        let state = self.state();
        let rows = state
            .listings
            .values()
            .filter_map(|row| {
                let stored = state
                    .characters
                    .iter()
                    .find(|stored| stored.character.id == row.seller)?;
                Some(LoadedListing {
                    row: row.clone(),
                    seller_name: stored.character.name.as_str().to_owned(),
                })
            })
            .collect();
        ready(Ok(rows))
    }
}
