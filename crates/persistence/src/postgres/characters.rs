//! [`CharacterRepository`] on PostgreSQL.

use super::Database;
use super::items;
use super::mates;
use super::rows::{self, Violation, database, db_id, ts_param};
use crate::character::{
    CHARACTER_SLOTS, Character, CharacterExtra, CharacterName, CharacterSnapshot, CharacterStats, NewCharacter,
    Position,
};
use crate::error::{CreateCharacterError, ReplaceCharactersError, RepoError, SaveCharacterError, SaveJointError};
use crate::realm::RealmWrite;
use crate::repository::{CharacterRepository, ReplaceAccount, Replaced, RepoFuture, check_binding, check_replacements};
use crate::time::Timestamp;
use ids::{AccountId, CharacterId, CharacterSlot, Class, Gender, HairColor, HairStyle, MapId};
use sqlx::Row;
use sqlx::postgres::{PgArguments, PgRow};

/// A query whose parameters are bound.
type PgQuery = sqlx::query::Query<'static, sqlx::Postgres, PgArguments>;

/// Binds a new character's columns to `query` as `$1` to `$22`, for `account`, in the order of the `INSERT`s below
/// (`account_id, slot, name, class, gender, hair_style, hair_color, level, level_xp, job_level, job_level_xp,
/// hero_level, hero_xp, hp, mp, gold, reputation, map_id, map_x, map_y, extra, extra_version`); the character's values
/// were checked to fit ([`NewCharacter::check_storable`]).
fn bind_new_character(query: PgQuery, account: i64, character: &NewCharacter) -> Result<PgQuery, RepoError> {
    let stats = &character.stats;
    let extra = serde_json::to_string(&stats.extra).map_err(|_| RepoError::Corrupt {
        column: "characters.extra",
    })?;
    Ok(query
        .bind(account)
        .bind(i16::from(character.slot.get()))
        .bind(character.name.as_str())
        .bind(i16::from(character.class.code()))
        .bind(i16::from(character.gender.code()))
        .bind(i16::from(character.hair_style.code()))
        .bind(i16::from(character.hair_color.code()))
        .bind(i16::from(stats.level))
        .bind(unsigned(stats.level_xp))
        .bind(i16::from(stats.job_level))
        .bind(unsigned(stats.job_level_xp))
        .bind(i16::from(stats.hero_level))
        .bind(unsigned(stats.hero_xp))
        .bind(i64::from(stats.hp))
        .bind(i64::from(stats.mp))
        .bind(unsigned(stats.gold))
        .bind(stats.reputation)
        .bind(i32::from(stats.position.map.get()))
        .bind(i32::from(stats.position.x))
        .bind(i32::from(stats.position.y))
        .bind(extra)
        .bind(CharacterExtra::VERSION))
}

/// The columns [`character_from_row`] reads (a macro, because `concat!` takes only literals).
macro_rules! character_columns {
    () => {
        "id, account_id, slot, name, class, gender, hair_style, hair_color, level, level_xp, job_level, job_level_xp, \
         hero_level, hero_xp, hp, mp, gold, reputation, map_id, map_x, map_y, extra::text AS extra, extra_version, \
         save_version"
    };
}

fn character_from_row(row: &PgRow) -> Result<Character, RepoError> {
    let extra_version: i16 = row.try_get("extra_version").map_err(database("reading a row"))?;
    let extra = rows::parsed(row, "extra", "characters.extra", |text: &str| {
        // Version 1 reads as version 2 without tattoos; a newer version is refused rather than read without its new
        // fields.
        CharacterExtra::reads(extra_version)
            .then(|| serde_json::from_str::<CharacterExtra>(text).ok())
            .flatten()
    })?;
    Ok(Character {
        id: CharacterId::new(rows::value::<i64, u64>(row, "id", "characters.id")?),
        account: AccountId::new(rows::value::<i64, u64>(row, "account_id", "characters.account_id")?),
        slot: rows::parsed(row, "slot", "characters.slot", |v: i16| {
            u8::try_from(v)
                .ok()
                .filter(|s| *s < CHARACTER_SLOTS)
                .map(CharacterSlot::new)
        })?,
        name: rows::parsed(row, "name", "characters.name", |s: &str| CharacterName::new(s).ok())?,
        class: rows::parsed(row, "class", "characters.class", |v: i16| {
            u8::try_from(v).ok().and_then(Class::from_code)
        })?,
        gender: rows::parsed(row, "gender", "characters.gender", |v: i16| {
            u8::try_from(v).ok().and_then(Gender::from_code)
        })?,
        hair_style: HairStyle::new(rows::value::<i16, u8>(row, "hair_style", "characters.hair_style")?),
        hair_color: HairColor::new(rows::value::<i16, u8>(row, "hair_color", "characters.hair_color")?),
        stats: CharacterStats {
            level: rows::value::<i16, u8>(row, "level", "characters.level")?,
            level_xp: rows::value::<i64, u64>(row, "level_xp", "characters.level_xp")?,
            job_level: rows::value::<i16, u8>(row, "job_level", "characters.job_level")?,
            job_level_xp: rows::value::<i64, u64>(row, "job_level_xp", "characters.job_level_xp")?,
            hero_level: rows::value::<i16, u8>(row, "hero_level", "characters.hero_level")?,
            hero_xp: rows::value::<i64, u64>(row, "hero_xp", "characters.hero_xp")?,
            hp: rows::value::<i64, u32>(row, "hp", "characters.hp")?,
            mp: rows::value::<i64, u32>(row, "mp", "characters.mp")?,
            gold: rows::value::<i64, u64>(row, "gold", "characters.gold")?,
            reputation: rows::value::<i64, i64>(row, "reputation", "characters.reputation")?,
            position: Position {
                map: MapId::new(rows::value::<i32, u16>(row, "map_id", "characters.map_id")?),
                x: rows::value::<i32, u16>(row, "map_x", "characters.map_x")?,
                y: rows::value::<i32, u16>(row, "map_y", "characters.map_y")?,
            },
            extra,
        },
        items: Vec::new(),
        mates: Vec::new(),
        save_version: rows::value::<i64, u64>(row, "save_version", "characters.save_version")?,
    })
}

/// Fills each character's items (every item, or only the worn ones), read in one query.
async fn with_items(
    connection: &mut sqlx::PgConnection,
    characters: &mut [Character],
    worn_only: bool,
) -> Result<(), RepoError> {
    let ids: Vec<i64> = characters.iter().filter_map(|c| db_id(c.id.get())).collect();
    for (owner, item) in items::items_of(connection, &ids, worn_only).await? {
        if let Some(character) = characters.iter_mut().find(|c| c.id == owner) {
            character.items.push(item);
        }
    }
    Ok(())
}

/// A `u64` value for a `bigint CHECK (>= 0)` column; [`CharacterStats::check_storable`] has checked that it fits.
fn unsigned(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
}

/// Writes a save's core columns and `extra` under its version check, locking the character's row: its database ID,
/// or [`SaveCharacterError::Stale`] / [`SaveCharacterError::UnknownCharacter`] with nothing written.
///
/// One statement. `target` locks the row (`FOR UPDATE`) and reads whether it is live and older than this save from the
/// row it locked: once a concurrent save or soft delete of the same character commits, the lock is taken on the newest
/// row and the values are read from it, never from the statement's older snapshot. The update writes only when those
/// values say so, and the answer is classified from the same values, so a save racing a delete reports the character
/// gone, and the higher version wins in any order.
async fn write_core(
    tx: &mut sqlx::PgConnection,
    snapshot: &CharacterSnapshot,
    version: u64,
) -> Result<i64, SaveCharacterError> {
    const SQL: &str = concat!(
        "WITH target AS (SELECT id, deleted_at IS NULL AS live, save_version < $17 AS newer ",
        "FROM characters WHERE id = $1 FOR UPDATE), ",
        "saved AS (UPDATE characters SET level = $2, level_xp = $3, job_level = $4, job_level_xp = $5, ",
        "hero_level = $6, hero_xp = $7, hp = $8, mp = $9, gold = $10, reputation = $11, map_id = $12, ",
        "map_x = $13, map_y = $14, extra = $15::jsonb, extra_version = $16, save_version = $17, ",
        "class = COALESCE($18, characters.class), hair_style = COALESCE($19, characters.hair_style), ",
        "gender = COALESCE($20, characters.gender), hair_color = COALESCE($21, characters.hair_color) ",
        "FROM target WHERE characters.id = target.id AND target.live AND target.newer ",
        "RETURNING characters.id) ",
        "SELECT EXISTS (SELECT 1 FROM saved) AS saved, ",
        "COALESCE((SELECT live FROM target), FALSE) AS live"
    );
    snapshot.check_storable()?;
    let version = i64::try_from(version).map_err(|_| RepoError::Unstorable {
        column: "characters.save_version",
    })?;
    let Some(id) = db_id(snapshot.id.get()) else {
        return Err(SaveCharacterError::UnknownCharacter);
    };
    let stats = &snapshot.stats;
    let extra = serde_json::to_string(&stats.extra).map_err(|_| RepoError::Unstorable {
        column: "characters.extra",
    })?;
    let row = sqlx::query(SQL)
        .bind(id)
        .bind(i16::from(stats.level))
        .bind(unsigned(stats.level_xp))
        .bind(i16::from(stats.job_level))
        .bind(unsigned(stats.job_level_xp))
        .bind(i16::from(stats.hero_level))
        .bind(unsigned(stats.hero_xp))
        .bind(i64::from(stats.hp))
        .bind(i64::from(stats.mp))
        .bind(unsigned(stats.gold))
        .bind(stats.reputation)
        .bind(i32::from(stats.position.map.get()))
        .bind(i32::from(stats.position.x))
        .bind(i32::from(stats.position.y))
        .bind(extra)
        .bind(CharacterExtra::VERSION)
        .bind(version)
        .bind(snapshot.looks.map(|looks| i16::from(looks.class.code())))
        .bind(snapshot.looks.map(|looks| i16::from(looks.hair_style.code())))
        .bind(snapshot.looks.map(|looks| i16::from(looks.gender.code())))
        .bind(snapshot.looks.map(|looks| i16::from(looks.hair_color.code())))
        .fetch_one(&mut *tx)
        .await
        .map_err(database("saving a character"))?;
    let saved: bool = row.try_get("saved").map_err(database("reading a row"))?;
    let live: bool = row.try_get("live").map_err(database("reading a row"))?;
    match (saved, live) {
        (true, _) => Ok(id),
        (false, true) => Err(SaveCharacterError::Stale),
        (false, false) => Err(SaveCharacterError::UnknownCharacter),
    }
}

/// Writes the rest of a save after its core columns and items: its companions' rows and its item and gold events.
async fn write_rest(tx: &mut sqlx::PgConnection, id: i64, snapshot: &CharacterSnapshot) -> Result<(), RepoError> {
    if let Some(mates) = &snapshot.mates {
        mates::replace(&mut *tx, id, mates).await?;
    }
    items::log(&mut *tx, id, &snapshot.events).await?;
    super::gold::log(&mut *tx, id, &snapshot.gold_events).await
}

/// Commits a save's transaction.
async fn commit(tx: sqlx::Transaction<'_, sqlx::Postgres>) -> Result<(), RepoError> {
    tx.commit().await.map_err(|e| match rows::violation(&e) {
        // The deferred one-item-per-place check: the snapshot's places were checked to differ.
        Some(Violation::Unique(_)) => RepoError::Unstorable { column: "items.place" },
        _ => database("committing a save")(e),
    })
}

impl CharacterRepository for Database {
    fn list_characters(&self, account: AccountId) -> RepoFuture<'_, Vec<Character>> {
        Box::pin(async move {
            const SQL: &str = concat!(
                "SELECT ",
                character_columns!(),
                " FROM characters WHERE account_id = $1 AND deleted_at IS NULL ORDER BY slot"
            );
            let Some(account) = db_id(account.get()) else {
                return Ok(Vec::new());
            };
            // One snapshot for the characters and their items: a save landing in between cannot show an item twice.
            let mut tx = self.pool().begin().await.map_err(database("starting a transaction"))?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
                .execute(&mut *tx)
                .await
                .map_err(database("starting a transaction"))?;
            let found = sqlx::query(SQL)
                .bind(account)
                .fetch_all(&mut *tx)
                .await
                .map_err(database("listing characters"))?;
            let mut characters = found.iter().map(character_from_row).collect::<Result<Vec<_>, _>>()?;
            with_items(&mut tx, &mut characters, true).await?;
            tx.commit().await.map_err(database("listing characters"))?;
            Ok(characters)
        })
    }

    fn character_in_slot(&self, account: AccountId, slot: CharacterSlot) -> RepoFuture<'_, Option<Character>> {
        Box::pin(async move {
            const SQL: &str = concat!(
                "SELECT ",
                character_columns!(),
                " FROM characters WHERE account_id = $1 AND slot = $2 AND deleted_at IS NULL"
            );
            let Some(account) = db_id(account.get()) else {
                return Ok(None);
            };
            // One snapshot for the character and its items (see `list_characters`).
            let mut tx = self.pool().begin().await.map_err(database("starting a transaction"))?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ READ ONLY")
                .execute(&mut *tx)
                .await
                .map_err(database("starting a transaction"))?;
            let row = sqlx::query(SQL)
                .bind(account)
                .bind(i16::from(slot.get()))
                .fetch_optional(&mut *tx)
                .await
                .map_err(database("reading a character slot"))?;
            let Some(mut character) = row.as_ref().map(character_from_row).transpose()? else {
                return Ok(None);
            };
            with_items(&mut tx, core::slice::from_mut(&mut character), false).await?;
            if let Some(id) = db_id(character.id.get()) {
                character.mates = mates::mates_of(&mut tx, &[id])
                    .await?
                    .into_iter()
                    .map(|(_, mate)| mate)
                    .collect();
            }
            tx.commit().await.map_err(database("reading a character slot"))?;
            Ok(Some(character))
        })
    }

    fn create_character(&self, character: NewCharacter) -> RepoFuture<'_, Character, CreateCharacterError> {
        Box::pin(async move {
            // One statement: the slot check and the insert see the same snapshot, and the unique indexes settle any
            // race. A taken slot inserts nothing (checked before the name, as the reference server does); a name taken
            // by a live character, or a slot filled concurrently, fails on its unique index.
            const SQL: &str = concat!(
                "INSERT INTO characters (account_id, slot, name, class, gender, hair_style, hair_color, level, ",
                "level_xp, job_level, job_level_xp, hero_level, hero_xp, hp, mp, gold, reputation, map_id, map_x, ",
                "map_y, extra, extra_version) ",
                "SELECT $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, ",
                "$21::jsonb, $22 ",
                "WHERE NOT EXISTS (SELECT 1 FROM characters WHERE account_id = $1 AND slot = $2 AND deleted_at IS NULL) ",
                "RETURNING id"
            );
            character.check_storable()?;
            check_binding(&character)?;
            let Some(account) = db_id(character.account.get()) else {
                return Err(RepoError::UnknownAccount.into());
            };
            // The character, its items and their events in one transaction: a refused creation stores no item.
            let mut tx = self.pool().begin().await.map_err(database("starting a transaction"))?;
            let inserted = bind_new_character(sqlx::query(SQL), account, &character)?
                .fetch_optional(&mut *tx)
                .await;
            let id = match inserted {
                Ok(Some(row)) => rows::value::<i64, i64>(&row, "id", "characters.id")?,
                Ok(None) => return Err(CreateCharacterError::SlotTaken),
                Err(e) => {
                    return Err(match rows::violation(&e) {
                        Some(Violation::Unique("characters_slot_unique")) => CreateCharacterError::SlotTaken,
                        Some(Violation::Unique("characters_name_unique")) => CreateCharacterError::NameTaken,
                        Some(Violation::ForeignKey) => RepoError::UnknownAccount.into(),
                        _ => database("creating a character")(e).into(),
                    });
                }
            };
            let ids = items::insert_new(&mut tx, id, &character.items).await?;
            items::log(
                &mut tx,
                id,
                &items::created(&character.items, &ids, "start", Timestamp::now()),
            )
            .await?;
            tx.commit().await.map_err(database("committing a character"))?;
            let id = CharacterId::new(u64::try_from(id).map_err(|_| RepoError::Corrupt {
                column: "characters.id",
            })?);
            Ok(character.into_character(id, &ids))
        })
    }

    fn delete_character(
        &self,
        account: AccountId,
        slot: CharacterSlot,
        now: Timestamp,
    ) -> RepoFuture<'_, Option<CharacterId>> {
        Box::pin(async move {
            // The deletion takes a save version of its own (a later save is refused anyway): its parcels' events.
            const SQL: &str = concat!(
                "UPDATE characters SET deleted_at = ",
                ts_param!(3),
                ", save_version = save_version + 1",
                " WHERE account_id = $1 AND slot = $2 AND deleted_at IS NULL RETURNING id, save_version"
            );
            let Some(account) = db_id(account.get()) else {
                return Ok(None);
            };
            // The character and its parcels in one transaction: a parcel is never left in an escrow nobody can claim.
            let mut tx = self.pool().begin().await.map_err(database("starting a transaction"))?;
            let row = sqlx::query(SQL)
                .bind(account)
                .bind(i16::from(slot.get()))
                .bind(rows::ts(now))
                .fetch_optional(&mut *tx)
                .await
                .map_err(database("deleting a character"))?;
            let Some(row) = row else {
                return Ok(None);
            };
            let id: i64 = row.try_get("id").map_err(database("reading a row"))?;
            let version = rows::value::<i64, u64>(&row, "save_version", "characters.save_version")?;
            super::mail::delete_parcels_of(&mut tx, id, version, now).await?;
            commit(tx).await?;
            Ok(Some(CharacterId::new(rows::value::<i64, u64>(
                &row,
                "id",
                "characters.id",
            )?)))
        })
    }

    fn save_character(&self, snapshot: CharacterSnapshot, version: u64) -> RepoFuture<'_, (), SaveCharacterError> {
        Box::pin(async move {
            // The core columns, the item rows and the events in one transaction, all under the version check: a stale
            // save (or one of a deleted character) rolls back before it wrote anything else.
            let mut tx = self.pool().begin().await.map_err(database("starting a transaction"))?;
            let id = write_core(&mut tx, &snapshot, version).await?;
            if let Some(items) = &snapshot.items {
                items::replace(&mut tx, id, items).await?;
            }
            write_rest(&mut tx, id, &snapshot).await?;
            commit(tx).await?;
            Ok(())
        })
    }

    fn save_characters(&self, parts: [(CharacterSnapshot, u64); 2]) -> RepoFuture<'_, (), SaveJointError> {
        Box::pin(async move {
            if parts[0].0.id == parts[1].0.id {
                return Err(RepoError::Unstorable {
                    column: "characters.id",
                }
                .into());
            }
            // Locked in ascending character order (`write_core` locks its row): two joint saves of one pair, in either
            // order of parts, take the locks in the same order and never deadlock.
            let order: [usize; 2] = if parts[0].0.id <= parts[1].0.id { [0, 1] } else { [1, 0] };
            let mut tx = self.pool().begin().await.map_err(database("starting a transaction"))?;
            let mut ids = [0i64; 2];
            for index in order {
                let (snapshot, version) = &parts[index];
                ids[index] = write_core(&mut tx, snapshot, *version)
                    .await
                    .map_err(|e| SaveJointError::of_part(index, e))?;
            }
            // Every delete of both before any write: an item one gives keeps its number with the other.
            let carried: Vec<(i64, &[crate::item::StoredItem])> = parts
                .iter()
                .zip(ids)
                .filter_map(|((snapshot, _), id)| snapshot.items.as_deref().map(|items| (id, items)))
                .collect();
            items::replace_all(&mut tx, &carried).await?;
            for ((snapshot, _), id) in parts.iter().zip(ids) {
                write_rest(&mut tx, id, snapshot).await.map_err(SaveJointError::Repo)?;
            }
            commit(tx).await?;
            Ok(())
        })
    }

    fn save_character_with(
        &self,
        snapshot: CharacterSnapshot,
        version: u64,
        write: RealmWrite,
    ) -> RepoFuture<'_, (), SaveCharacterError> {
        Box::pin(async move {
            write.check_storable()?;
            write.check_actor(snapshot.id)?;
            let mut tx = self.pool().begin().await.map_err(database("starting a transaction"))?;
            let id = write_core(&mut tx, &snapshot, version).await?;
            if let Some(items) = &snapshot.items {
                items::replace(&mut tx, id, items).await?;
            }
            write_rest(&mut tx, id, &snapshot).await?;
            super::realm::apply(&mut tx, &write).await?;
            commit(tx).await?;
            Ok(())
        })
    }

    fn replace_characters(
        &self,
        account: ReplaceAccount,
        characters: Vec<NewCharacter>,
        save_version: u64,
        now: Timestamp,
    ) -> RepoFuture<'_, Replaced, ReplaceCharactersError> {
        Box::pin(async move {
            const CREATE_ACCOUNT: &str =
                "INSERT INTO accounts (login, credential, role, status) VALUES ($1, $2, $3, $4) RETURNING id";
            const FIND_ACCOUNT: &str = "SELECT id FROM accounts WHERE id = $1";
            const DELETE_SLOTS: &str = concat!(
                "UPDATE characters SET deleted_at = ",
                ts_param!(3),
                " WHERE account_id = $1 AND slot = ANY($2) AND deleted_at IS NULL"
            );
            const INSERT: &str = concat!(
                "INSERT INTO characters (account_id, slot, name, class, gender, hair_style, hair_color, level, ",
                "level_xp, job_level, job_level_xp, hero_level, hero_xp, hp, mp, gold, reputation, map_id, map_x, ",
                "map_y, extra, extra_version, save_version) ",
                "VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19, $20, ",
                "$21::jsonb, $22, $23) RETURNING id"
            );
            check_replacements(&characters, save_version)?;
            let version = unsigned(save_version);
            // One transaction: an error on the way drops it, which rolls everything back.
            let mut tx = self.pool().begin().await.map_err(database("starting a transaction"))?;
            let id = match &account {
                ReplaceAccount::Existing(id) => {
                    let Some(id) = db_id(id.get()) else {
                        return Err(RepoError::UnknownAccount.into());
                    };
                    sqlx::query(FIND_ACCOUNT)
                        .bind(id)
                        .fetch_optional(&mut *tx)
                        .await
                        .map_err(database("reading an account"))?
                        .ok_or(RepoError::UnknownAccount)?;
                    id
                }
                ReplaceAccount::New(new) => {
                    let inserted = sqlx::query(CREATE_ACCOUNT)
                        .bind(new.login.as_str())
                        .bind(new.credential.as_str())
                        .bind(new.role.code())
                        .bind(new.status.code())
                        .fetch_one(&mut *tx)
                        .await
                        .map_err(|e| match rows::violation(&e) {
                            Some(Violation::Unique("accounts_login_unique")) => ReplaceCharactersError::LoginTaken,
                            _ => database("creating an account")(e).into(),
                        })?;
                    rows::value::<i64, i64>(&inserted, "id", "accounts.id")?
                }
            };
            let slots: Vec<i16> = characters.iter().map(|c| i16::from(c.slot.get())).collect();
            sqlx::query(DELETE_SLOTS)
                .bind(id)
                .bind(slots)
                .bind(rows::ts(now))
                .execute(&mut *tx)
                .await
                .map_err(database("deleting characters"))?;
            let account_id = AccountId::new(u64::try_from(id).unwrap_or_default());
            let mut stored = Vec::with_capacity(characters.len());
            let at = now;
            for mut character in characters {
                character.account = account_id;
                let row = bind_new_character(sqlx::query(INSERT), id, &character)?
                    .bind(version)
                    .fetch_one(&mut *tx)
                    .await
                    .map_err(|e| match rows::violation(&e) {
                        Some(Violation::Unique("characters_name_unique")) => ReplaceCharactersError::NameTaken,
                        Some(Violation::Unique("characters_slot_unique")) => ReplaceCharactersError::SlotTwice,
                        Some(Violation::ForeignKey) => RepoError::UnknownAccount.into(),
                        _ => database("creating a character")(e).into(),
                    })?;
                let character_id = rows::value::<i64, i64>(&row, "id", "characters.id")?;
                let ids = items::insert_new(&mut tx, character_id, &character.items).await?;
                items::log(
                    &mut tx,
                    character_id,
                    &items::created(&character.items, &ids, "fixture", at),
                )
                .await?;
                let character_id = CharacterId::new(u64::try_from(character_id).map_err(|_| RepoError::Corrupt {
                    column: "characters.id",
                })?);
                let mut created = character.into_character(character_id, &ids);
                created.save_version = save_version;
                stored.push(created);
            }
            tx.commit().await.map_err(database("committing the characters"))?;
            Ok(Replaced {
                account: account_id,
                characters: stored,
            })
        })
    }

    fn count_on_maps<'a>(&'a self, maps: &'a [MapId]) -> RepoFuture<'a, Vec<(MapId, u64)>> {
        Box::pin(async move {
            // A plan's question, asked rarely: a scan of the live characters is fine, no index on the map.
            const SQL: &str = "SELECT map_id, count(*) AS characters FROM characters \
                               WHERE deleted_at IS NULL AND map_id = ANY($1) GROUP BY map_id ORDER BY map_id";
            if maps.is_empty() {
                return Ok(Vec::new());
            }
            let maps: Vec<i32> = maps.iter().map(|map| i32::from(map.get())).collect();
            let found = sqlx::query(SQL)
                .bind(maps)
                .fetch_all(self.pool())
                .await
                .map_err(database("counting the characters on maps"))?;
            found
                .iter()
                .map(|row| {
                    Ok((
                        MapId::new(rows::value::<i32, u16>(row, "map_id", "characters.map_id")?),
                        rows::value::<i64, u64>(row, "characters", "characters.count")?,
                    ))
                })
                .collect()
        })
    }
}
