//! [`CharacterRepository`] on PostgreSQL.

use super::Database;
use super::rows::{self, Violation, database, db_id, ts_param};
use crate::character::{
    CHARACTER_SLOTS, Character, CharacterExtra, CharacterName, CharacterStats, NewCharacter, Position,
};
use crate::error::{CreateCharacterError, RepoError};
use crate::repository::{CharacterRepository, RepoFuture};
use crate::time::Timestamp;
use ids::{AccountId, CharacterId, CharacterSlot, Class, Gender, HairColor, HairStyle, MapId};
use sqlx::Row;
use sqlx::postgres::PgRow;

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
        // Version 1 is the only one so far; a newer version is refused rather than read without its new fields.
        (extra_version == CharacterExtra::VERSION)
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
        save_version: rows::value::<i64, u64>(row, "save_version", "characters.save_version")?,
    })
}

/// A `u64` value for a `bigint CHECK (>= 0)` column; [`NewCharacter::check_storable`] has checked that it fits.
fn unsigned(value: u64) -> i64 {
    i64::try_from(value).unwrap_or(i64::MAX)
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
            let found = sqlx::query(SQL)
                .bind(account)
                .fetch_all(self.pool())
                .await
                .map_err(database("listing characters"))?;
            found.iter().map(character_from_row).collect()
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
            let row = sqlx::query(SQL)
                .bind(account)
                .bind(i16::from(slot.get()))
                .fetch_optional(self.pool())
                .await
                .map_err(database("reading a character slot"))?;
            row.as_ref().map(character_from_row).transpose()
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
            let Some(account) = db_id(character.account.get()) else {
                return Err(RepoError::UnknownAccount.into());
            };
            let stats = &character.stats;
            let extra = serde_json::to_string(&stats.extra).map_err(|_| RepoError::Corrupt {
                column: "characters.extra",
            })?;
            let inserted = sqlx::query(SQL)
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
                .bind(CharacterExtra::VERSION)
                .fetch_optional(self.pool())
                .await;
            match inserted {
                Ok(Some(row)) => {
                    let id = CharacterId::new(rows::value::<i64, u64>(&row, "id", "characters.id")?);
                    Ok(character.into_character(id))
                }
                Ok(None) => Err(CreateCharacterError::SlotTaken),
                Err(e) => Err(match rows::violation(&e) {
                    Some(Violation::Unique("characters_slot_unique")) => CreateCharacterError::SlotTaken,
                    Some(Violation::Unique("characters_name_unique")) => CreateCharacterError::NameTaken,
                    Some(Violation::ForeignKey) => RepoError::UnknownAccount.into(),
                    _ => database("creating a character")(e).into(),
                }),
            }
        })
    }

    fn delete_character(
        &self,
        account: AccountId,
        slot: CharacterSlot,
        now: Timestamp,
    ) -> RepoFuture<'_, Option<CharacterId>> {
        Box::pin(async move {
            const SQL: &str = concat!(
                "UPDATE characters SET deleted_at = ",
                ts_param!(3),
                " WHERE account_id = $1 AND slot = $2 AND deleted_at IS NULL RETURNING id"
            );
            let Some(account) = db_id(account.get()) else {
                return Ok(None);
            };
            let row = sqlx::query(SQL)
                .bind(account)
                .bind(i16::from(slot.get()))
                .bind(now.unix_micros())
                .fetch_optional(self.pool())
                .await
                .map_err(database("deleting a character"))?;
            row.map(|row| Ok(CharacterId::new(rows::value::<i64, u64>(&row, "id", "characters.id")?)))
                .transpose()
        })
    }
}
