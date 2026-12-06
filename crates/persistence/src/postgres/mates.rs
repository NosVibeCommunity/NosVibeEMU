//! The `mates` rows (migration 0005): a character's companions, read with it and replaced by its saves.

use super::rows::{self, database};
use crate::error::RepoError;
use crate::mate::{MateKind, StoredMate};
use ids::{CharacterId, MonsterVnum};
use sqlx::Row;
use sqlx::postgres::PgRow;

fn mate_from_row(row: &PgRow) -> Result<(CharacterId, StoredMate), RepoError> {
    let owner = CharacterId::new(rows::value::<i64, u64>(row, "character_id", "mates.character_id")?);
    let kind = rows::parsed(row, "kind", "mates.kind", MateKind::from_code)?;
    let mate = StoredMate {
        kind,
        slot: rows::parsed(row, "slot", "mates.slot", |v: i16| {
            u8::try_from(v).ok().filter(|slot| *slot < kind.slots())
        })?,
        vnum: MonsterVnum::new(rows::value::<i64, u32>(row, "vnum", "mates.vnum")?),
        level: rows::parsed(row, "level", "mates.level", |v: i16| {
            u8::try_from(v).ok().filter(|level| *level > 0)
        })?,
        xp: rows::value::<i64, u64>(row, "xp", "mates.xp")?,
        loyalty: rows::value::<i32, u16>(row, "loyalty", "mates.loyalty")?,
        hp: rows::value::<i64, u32>(row, "hp", "mates.hp")?,
        mp: rows::value::<i64, u32>(row, "mp", "mates.mp")?,
        name: row
            .try_get::<Option<String>, _>("name")
            .map_err(database("reading a row"))?,
        in_team: row.try_get("in_team").map_err(database("reading a row"))?,
        skin: rows::value::<i32, u16>(row, "skin", "mates.skin")?,
    };
    Ok((owner, mate))
}

/// The companions of `characters`, by character, kind and slot.
pub(super) async fn mates_of(
    connection: &mut sqlx::PgConnection,
    characters: &[i64],
) -> Result<Vec<(CharacterId, StoredMate)>, RepoError> {
    const SQL: &str = concat!(
        "SELECT character_id, kind, slot, vnum, level, xp, loyalty, hp, mp, name, in_team, skin FROM mates ",
        "WHERE character_id = ANY($1) ORDER BY character_id, kind, slot"
    );
    let rows = sqlx::query(SQL)
        .bind(characters)
        .fetch_all(connection)
        .await
        .map_err(database("reading companions"))?;
    rows.iter().map(mate_from_row).collect()
}

/// Makes a character's `mates` rows `mates` (checked by the caller): each written, the others deleted.
pub(super) async fn replace(
    connection: &mut sqlx::PgConnection,
    character: i64,
    mates: &[StoredMate],
) -> Result<(), RepoError> {
    const DELETE: &str = "DELETE FROM mates WHERE character_id = $1";
    const INSERT: &str = concat!(
        "INSERT INTO mates (character_id, kind, slot, vnum, level, xp, loyalty, hp, mp, name, in_team, skin) ",
        "SELECT $1, * FROM UNNEST($2::smallint[], $3::smallint[], $4::bigint[], $5::smallint[], $6::bigint[], ",
        "$7::integer[], $8::bigint[], $9::bigint[], $10::text[], $11::boolean[], $12::integer[])"
    );
    // A companion's row changes in place: the whole list is a few rows, written in one statement after the delete,
    // in the save's transaction (a swap of team members is one save).
    sqlx::query(DELETE)
        .bind(character)
        .execute(&mut *connection)
        .await
        .map_err(database("replacing companions"))?;
    if mates.is_empty() {
        return Ok(());
    }
    let column = |f: fn(&StoredMate) -> i64| mates.iter().map(f).collect::<Vec<i64>>();
    let small = |f: fn(&StoredMate) -> i16| mates.iter().map(f).collect::<Vec<i16>>();
    let int = |f: fn(&StoredMate) -> i32| mates.iter().map(f).collect::<Vec<i32>>();
    sqlx::query(INSERT)
        .bind(character)
        .bind(small(|m| m.kind.code()))
        .bind(small(|m| i16::from(m.slot)))
        .bind(column(|m| i64::from(m.vnum.get())))
        .bind(small(|m| i16::from(m.level)))
        .bind(column(|m| i64::try_from(m.xp).unwrap_or(i64::MAX)))
        .bind(int(|m| i32::from(m.loyalty)))
        .bind(column(|m| i64::from(m.hp)))
        .bind(column(|m| i64::from(m.mp)))
        .bind(mates.iter().map(|m| m.name.clone()).collect::<Vec<Option<String>>>())
        .bind(mates.iter().map(|m| m.in_team).collect::<Vec<bool>>())
        .bind(int(|m| i32::from(m.skin)))
        .execute(&mut *connection)
        .await
        .map_err(database("replacing companions"))?;
    Ok(())
}
