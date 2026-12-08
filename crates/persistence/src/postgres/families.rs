//! The families' rows on PostgreSQL (migration 0008, D163, D164): a family write inside a character's save or alone
//! ([`apply`]), the realm's load at its start ([`load`]), and the warehouse's escrow rows for the realm audit
//! ([`escrow`]).

use super::rows::{self, database, db_id, ts, ts_column, ts_param};
use crate::error::RepoError;
use crate::family::escrow_row;
use crate::family::{
    FamilyWriteRow, LOADED_LOGS, LoadedFamilyRow, LoadedFamilyRows, StoredFamily, StoredFamilyLog, StoredFamilyMember,
    StoredFamilyRights, StoredStashItem, StoredStashLog, snapshot_json, snapshot_of,
};
use crate::realm::EscrowRow;
use ids::{CharacterId, FamilyId};
use sqlx::Row;
use sqlx::postgres::{PgConnection, PgRow};
use std::collections::BTreeMap;

fn id_of(family: FamilyId) -> Result<i64, RepoError> {
    db_id(family.get()).ok_or(RepoError::Unstorable { column: "families.id" })
}

fn big(value: u64, column: &'static str) -> Result<i64, RepoError> {
    i64::try_from(value).map_err(|_| RepoError::Unstorable { column })
}

/// Checks and raises a family's version (a durable operation's write): refused as unstorable when another write moved
/// it (the realm serializes them, so it never should) or the family is disbanded.
async fn bump(connection: &mut PgConnection, family: FamilyId, version: u64) -> Result<(), RepoError> {
    const SQL: &str = "UPDATE families SET version = version + 1 WHERE id = $1 AND version = $2 AND deleted_at IS NULL";
    let done = sqlx::query(SQL)
        .bind(id_of(family)?)
        .bind(big(version, "families.version")?)
        .execute(&mut *connection)
        .await
        .map_err(database("raising a family's version"))?;
    if done.rows_affected() == 1 {
        Ok(())
    } else {
        Err(RepoError::Unstorable {
            column: "families.version",
        })
    }
}

async fn write_member(
    connection: &mut PgConnection,
    family: i64,
    member: &StoredFamilyMember,
) -> Result<(), RepoError> {
    const SQL: &str = concat!(
        "INSERT INTO family_members (character_id, family_id, authority, title, daily_message, daily_message_day, ",
        "experience, joined_at, last_online_at) VALUES ($1, $2, $3, $4, $5, $6, $7, ",
        ts_param!(8),
        ", ",
        ts_param!(9),
        ") ON CONFLICT (character_id) DO UPDATE SET authority = EXCLUDED.authority, title = EXCLUDED.title, ",
        "daily_message = EXCLUDED.daily_message, daily_message_day = EXCLUDED.daily_message_day, ",
        "experience = EXCLUDED.experience, last_online_at = EXCLUDED.last_online_at ",
        "WHERE family_members.family_id = EXCLUDED.family_id"
    );
    let unknown = || RepoError::Unstorable {
        column: "family_members.character_id",
    };
    let character = db_id(member.character.get()).ok_or_else(unknown)?;
    let done = sqlx::query(SQL)
        .bind(character)
        .bind(family)
        .bind(member.authority)
        .bind(member.title)
        .bind(&member.daily_message)
        .bind(member.daily_message_day)
        .bind(big(member.experience, "family_members.experience")?)
        .bind(ts(member.joined_at))
        .bind(ts(member.last_online_at))
        .execute(&mut *connection)
        .await
        .map_err(|e| match rows::violation(&e) {
            Some(rows::Violation::ForeignKey) => unknown(),
            Some(rows::Violation::Unique(_)) => RepoError::Unstorable {
                column: "family_members.authority",
            },
            _ => database("writing a family member")(e),
        })?;
    // A row of the character in another family (it never should: the realm keeps one family per character) is
    // refused, not moved.
    if done.rows_affected() == 1 {
        Ok(())
    } else {
        Err(unknown())
    }
}

async fn write_log(
    connection: &mut PgConnection,
    family: i64,
    log: &StoredFamilyLog,
    max_logs: u16,
) -> Result<(), RepoError> {
    const SQL: &str = concat!(
        "INSERT INTO family_logs (family_id, kind, actor, arg1, arg2, arg3, at) VALUES ($1, $2, $3, $4, $5, $6, ",
        ts_param!(7),
        ")"
    );
    // The newest `max_logs` stay (D163: the references' trim skipped every other entry).
    const TRIM: &str = "DELETE FROM family_logs WHERE family_id = $1 AND id NOT IN \
                        (SELECT id FROM family_logs WHERE family_id = $1 ORDER BY id DESC LIMIT $2)";
    let [a, b, c] = &log.args;
    sqlx::query(SQL)
        .bind(family)
        .bind(log.kind)
        .bind(&log.actor)
        .bind(a)
        .bind(b)
        .bind(c)
        .bind(ts(log.at))
        .execute(&mut *connection)
        .await
        .map_err(database("writing a family log"))?;
    sqlx::query(TRIM)
        .bind(family)
        .bind(i64::from(max_logs.max(1)))
        .execute(&mut *connection)
        .await
        .map_err(database("trimming the family logs"))?;
    Ok(())
}

#[expect(clippy::too_many_arguments, reason = "the row's columns")]
async fn write_family_row(
    connection: &mut PgConnection,
    family: i64,
    level: i16,
    experience: u64,
    faction: i16,
    head_gender: i16,
    notice: &str,
    rights: &StoredFamilyRights,
) -> Result<(), RepoError> {
    const SQL: &str = "UPDATE families SET level = $2, experience = $3, faction = $4, head_gender = $5, notice = $6, \
                       keeper_can_invite = $7, keeper_can_notice = $8, keeper_can_shout = $9, keeper_can_history = $10, \
                       keeper_warehouse = $11, member_can_history = $12, member_warehouse = $13 \
                       WHERE id = $1 AND deleted_at IS NULL";
    sqlx::query(SQL)
        .bind(family)
        .bind(level)
        .bind(big(experience, "families.experience")?)
        .bind(faction)
        .bind(head_gender)
        .bind(notice)
        .bind(rights.keeper_invite)
        .bind(rights.keeper_notice)
        .bind(rights.keeper_shout)
        .bind(rights.keeper_history)
        .bind(rights.keeper_warehouse)
        .bind(rights.member_history)
        .bind(rights.member_warehouse)
        .execute(&mut *connection)
        .await
        .map_err(database("writing a family"))?;
    Ok(())
}

/// Writes a family write's rows inside the transaction of `connection` (checked).
pub(super) async fn apply(connection: &mut PgConnection, write: &FamilyWriteRow) -> Result<(), RepoError> {
    write.check_storable()?;
    match write {
        FamilyWriteRow::Create(family) => create(connection, family).await,
        FamilyWriteRow::Upgrade { family, version, vnum } => {
            const SQL: &str = "INSERT INTO family_upgrades (family_id, vnum) VALUES ($1, $2)";
            bump(connection, *family, *version).await?;
            sqlx::query(SQL)
                .bind(id_of(*family)?)
                .bind(i32::try_from(*vnum).map_err(|_| RepoError::Unstorable {
                    column: "family_upgrades.vnum",
                })?)
                .execute(&mut *connection)
                .await
                .map_err(|e| match rows::violation(&e) {
                    Some(rows::Violation::Unique(_)) => RepoError::Unstorable {
                        column: "family_upgrades.vnum",
                    },
                    _ => database("writing a family upgrade")(e),
                })?;
            Ok(())
        }
        FamilyWriteRow::Stash {
            family,
            version,
            slots,
            log,
            max_logs,
        } => stash(connection, *family, *version, slots, log.as_ref(), *max_logs).await,
        FamilyWriteRow::Family {
            family,
            level,
            experience,
            faction,
            head_gender,
            notice,
            rights,
        } => {
            write_family_row(
                connection,
                id_of(*family)?,
                *level,
                *experience,
                *faction,
                *head_gender,
                notice,
                rights,
            )
            .await
        }
        FamilyWriteRow::Member {
            family,
            character,
            member,
        } => match member {
            Some(member) => write_member(connection, id_of(*family)?, member).await,
            None => {
                const SQL: &str = "DELETE FROM family_members WHERE character_id = $1 AND family_id = $2";
                let character = db_id(character.get()).ok_or(RepoError::Unstorable {
                    column: "family_members.character_id",
                })?;
                sqlx::query(SQL)
                    .bind(character)
                    .bind(id_of(*family)?)
                    .execute(&mut *connection)
                    .await
                    .map_err(database("deleting a family member"))?;
                Ok(())
            }
        },
        FamilyWriteRow::Members { family, members } => {
            // In order, in the write's one transaction: the member who stops being the head first, so the unique head
            // index (`family_members_head_uniq`) holds after each row.
            let id = id_of(*family)?;
            for member in members {
                write_member(connection, id, member).await?;
            }
            Ok(())
        }
        FamilyWriteRow::Log { family, log, max_logs } => write_log(connection, id_of(*family)?, log, *max_logs).await,
        FamilyWriteRow::Disband { family, at } => {
            const MEMBERS: &str = "DELETE FROM family_members WHERE family_id = $1";
            const FAMILY: &str = concat!(
                "UPDATE families SET deleted_at = ",
                ts_param!(2),
                " WHERE id = $1 AND deleted_at IS NULL"
            );
            let id = id_of(*family)?;
            sqlx::query(MEMBERS)
                .bind(id)
                .execute(&mut *connection)
                .await
                .map_err(database("deleting a family's members"))?;
            sqlx::query(FAMILY)
                .bind(id)
                .bind(ts(*at))
                .execute(&mut *connection)
                .await
                .map_err(database("disbanding a family"))?;
            Ok(())
        }
    }
}

async fn create(connection: &mut PgConnection, family: &StoredFamily) -> Result<(), RepoError> {
    const SQL: &str = "INSERT INTO families (id, name, level, experience, faction, head_gender, notice, \
                       keeper_can_invite, keeper_can_notice, keeper_can_shout, keeper_can_history, keeper_warehouse, \
                       member_can_history, member_warehouse, version) \
                       VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15)";
    const UPGRADE: &str = "INSERT INTO family_upgrades (family_id, vnum) VALUES ($1, $2)";
    let id = id_of(family.id)?;
    let r = &family.rights;
    sqlx::query(SQL)
        .bind(id)
        .bind(&family.name)
        .bind(family.level)
        .bind(big(family.experience, "families.experience")?)
        .bind(family.faction)
        .bind(family.head_gender)
        .bind(&family.notice)
        .bind(r.keeper_invite)
        .bind(r.keeper_notice)
        .bind(r.keeper_shout)
        .bind(r.keeper_history)
        .bind(r.keeper_warehouse)
        .bind(r.member_history)
        .bind(r.member_warehouse)
        .bind(big(family.version, "families.version")?)
        .execute(&mut *connection)
        .await
        .map_err(|e| match rows::violation(&e) {
            Some(rows::Violation::Unique(_)) => RepoError::Unstorable {
                column: "families.name",
            },
            _ => database("writing a family")(e),
        })?;
    for &vnum in &family.upgrades {
        sqlx::query(UPGRADE)
            .bind(id)
            .bind(i32::try_from(vnum).map_err(|_| RepoError::Unstorable {
                column: "family_upgrades.vnum",
            })?)
            .execute(&mut *connection)
            .await
            .map_err(database("writing a family upgrade"))?;
    }
    for member in &family.members {
        write_member(connection, id, member).await?;
    }
    Ok(())
}

async fn stash(
    connection: &mut PgConnection,
    family: FamilyId,
    version: u64,
    slots: &[(u16, Option<StoredStashItem>)],
    log: Option<&StoredStashLog>,
    max_logs: u16,
) -> Result<(), RepoError> {
    const CLEAR: &str = "DELETE FROM family_warehouse_items WHERE family_id = $1 AND slot = ANY($2)";
    const SET: &str = "INSERT INTO family_warehouse_items (family_id, slot, item_id, item_snapshot) \
                       VALUES ($1, $2, $3, $4::jsonb)";
    const LOG: &str = concat!(
        "INSERT INTO family_warehouse_logs (family_id, kind, actor, vnum, amount, at) VALUES ($1, $2, $3, $4, $5, ",
        ts_param!(6),
        ")"
    );
    const TRIM: &str = "DELETE FROM family_warehouse_logs WHERE family_id = $1 AND id NOT IN \
                        (SELECT id FROM family_warehouse_logs WHERE family_id = $1 ORDER BY id DESC LIMIT $2)";
    bump(connection, family, version).await?;
    let id = id_of(family)?;
    // Every slot it touches cleared first, then filled: an item that moves between two of them keeps its number.
    let touched: Vec<i16> = slots
        .iter()
        .map(|(slot, _)| i16::try_from(*slot).unwrap_or(i16::MAX))
        .collect();
    sqlx::query(CLEAR)
        .bind(id)
        .bind(&touched)
        .execute(&mut *connection)
        .await
        .map_err(database("clearing warehouse slots"))?;
    for (slot, item) in slots {
        let Some(item) = item else {
            continue;
        };
        let item_id = big(item.item.id.get(), "family_warehouse_items.item_id")?;
        sqlx::query(SET)
            .bind(id)
            .bind(i16::try_from(*slot).unwrap_or(i16::MAX))
            .bind(item_id)
            .bind(snapshot_json(item)?)
            .execute(&mut *connection)
            .await
            .map_err(|e| match rows::violation(&e) {
                Some(rows::Violation::Unique(_)) => RepoError::Unstorable {
                    column: "family_warehouse_items.item_id",
                },
                _ => database("writing a warehouse slot")(e),
            })?;
    }
    if let Some(log) = log {
        sqlx::query(LOG)
            .bind(id)
            .bind(i16::from(log.withdraw))
            .bind(&log.actor)
            .bind(i32::try_from(log.vnum).unwrap_or(i32::MAX))
            .bind(i32::try_from(log.amount).unwrap_or(i32::MAX))
            .bind(ts(log.at))
            .execute(&mut *connection)
            .await
            .map_err(database("writing a warehouse log"))?;
        sqlx::query(TRIM)
            .bind(id)
            .bind(i64::from(max_logs.max(1)))
            .execute(&mut *connection)
            .await
            .map_err(database("trimming the warehouse logs"))?;
    }
    Ok(())
}

fn small<T: TryFrom<i16>>(row: &PgRow, name: &'static str, column: &'static str) -> Result<T, RepoError> {
    rows::value::<i16, T>(row, name, column)
}

/// Every live family with its rows, in one snapshot (the realm's start).
pub(super) async fn load(connection: &mut PgConnection) -> Result<LoadedFamilyRows, RepoError> {
    const FAMILIES: &str = "SELECT id, name, level, experience, faction, head_gender, notice, keeper_can_invite, \
                            keeper_can_notice, keeper_can_shout, keeper_can_history, keeper_warehouse, \
                            member_can_history, member_warehouse, version FROM families WHERE deleted_at IS NULL \
                            ORDER BY id";
    const NEXT: &str = "SELECT COALESCE(MAX(id), 0) AS last FROM families";
    const UPGRADES: &str = "SELECT u.family_id, u.vnum FROM family_upgrades u JOIN families f ON f.id = u.family_id \
                            WHERE f.deleted_at IS NULL ORDER BY u.family_id, u.vnum";
    const MEMBERS: &str = concat!(
        "SELECT m.family_id, m.character_id, m.authority, m.title, m.daily_message, m.daily_message_day, m.experience, ",
        ts_column!("m.joined_at"),
        " AS joined_at, ",
        ts_column!("m.last_online_at"),
        " AS last_online_at, c.name, c.level, c.hero_level, c.class, c.gender ",
        "FROM family_members m JOIN characters c ON c.id = m.character_id ",
        "JOIN families f ON f.id = m.family_id WHERE f.deleted_at IS NULL AND c.deleted_at IS NULL ",
        "ORDER BY m.family_id, m.character_id"
    );
    const STASH: &str = "SELECT s.family_id, s.slot, s.item_snapshot::text AS snapshot FROM family_warehouse_items s \
                         JOIN families f ON f.id = s.family_id WHERE f.deleted_at IS NULL ORDER BY s.family_id, s.slot";
    const LOGS: &str = concat!(
        "SELECT family_id, kind, actor, arg1, arg2, arg3, ",
        ts_column!("at"),
        " AS at FROM (SELECT l.*, ROW_NUMBER() OVER (PARTITION BY l.family_id ORDER BY l.id DESC) AS n ",
        "FROM family_logs l JOIN families f ON f.id = l.family_id WHERE f.deleted_at IS NULL) x ",
        "WHERE n <= $1 ORDER BY family_id, id"
    );
    const STASH_LOGS: &str = concat!(
        "SELECT family_id, kind, actor, vnum, amount, ",
        ts_column!("at"),
        " AS at FROM (SELECT l.*, ROW_NUMBER() OVER (PARTITION BY l.family_id ORDER BY l.id DESC) AS n ",
        "FROM family_warehouse_logs l JOIN families f ON f.id = l.family_id WHERE f.deleted_at IS NULL) x ",
        "WHERE n <= $1 ORDER BY family_id, id"
    );
    let mut families: BTreeMap<i64, LoadedFamilyRow> = BTreeMap::new();
    for row in sqlx::query(FAMILIES)
        .fetch_all(&mut *connection)
        .await
        .map_err(database("reading the families"))?
    {
        let id: i64 = row.try_get("id").map_err(database("reading a row"))?;
        let get_bool =
            |name: &'static str| -> Result<bool, RepoError> { row.try_get(name).map_err(database("reading a row")) };
        let family = StoredFamily {
            id: FamilyId::new(rows::value::<i64, u64>(&row, "id", "families.id")?),
            name: row.try_get("name").map_err(database("reading a row"))?,
            level: row.try_get("level").map_err(database("reading a row"))?,
            experience: rows::value::<i64, u64>(&row, "experience", "families.experience")?,
            faction: row.try_get("faction").map_err(database("reading a row"))?,
            head_gender: row.try_get("head_gender").map_err(database("reading a row"))?,
            notice: row.try_get("notice").map_err(database("reading a row"))?,
            rights: StoredFamilyRights {
                keeper_invite: get_bool("keeper_can_invite")?,
                keeper_notice: get_bool("keeper_can_notice")?,
                keeper_shout: get_bool("keeper_can_shout")?,
                keeper_history: get_bool("keeper_can_history")?,
                keeper_warehouse: row.try_get("keeper_warehouse").map_err(database("reading a row"))?,
                member_history: get_bool("member_can_history")?,
                member_warehouse: row.try_get("member_warehouse").map_err(database("reading a row"))?,
            },
            version: rows::value::<i64, u64>(&row, "version", "families.version")?,
            upgrades: Vec::new(),
            members: Vec::new(),
        };
        families.insert(
            id,
            LoadedFamilyRow {
                family,
                stash: Vec::new(),
                logs: Vec::new(),
                stash_logs: Vec::new(),
            },
        );
    }
    let last: i64 = sqlx::query(NEXT)
        .fetch_one(&mut *connection)
        .await
        .map_err(database("reading the families' numbers"))?
        .try_get("last")
        .map_err(database("reading a row"))?;
    for row in sqlx::query(UPGRADES)
        .fetch_all(&mut *connection)
        .await
        .map_err(database("reading the family upgrades"))?
    {
        let id: i64 = row.try_get("family_id").map_err(database("reading a row"))?;
        let vnum = rows::value::<i32, u32>(&row, "vnum", "family_upgrades.vnum")?;
        if let Some(family) = families.get_mut(&id) {
            family.family.upgrades.push(vnum);
        }
    }
    for row in sqlx::query(MEMBERS)
        .fetch_all(&mut *connection)
        .await
        .map_err(database("reading the family members"))?
    {
        let id: i64 = row.try_get("family_id").map_err(database("reading a row"))?;
        let member = StoredFamilyMember {
            character: CharacterId::new(rows::value::<i64, u64>(
                &row,
                "character_id",
                "family_members.character_id",
            )?),
            authority: row.try_get("authority").map_err(database("reading a row"))?,
            title: row.try_get("title").map_err(database("reading a row"))?,
            daily_message: row.try_get("daily_message").map_err(database("reading a row"))?,
            daily_message_day: row.try_get("daily_message_day").map_err(database("reading a row"))?,
            experience: rows::value::<i64, u64>(&row, "experience", "family_members.experience")?,
            joined_at: rows::timestamp(&row, "joined_at")?,
            last_online_at: rows::timestamp(&row, "last_online_at")?,
            name: row.try_get("name").map_err(database("reading a row"))?,
            level: small(&row, "level", "characters.level")?,
            hero_level: small(&row, "hero_level", "characters.hero_level")?,
            class: small(&row, "class", "characters.class")?,
            gender: small(&row, "gender", "characters.gender")?,
        };
        if let Some(family) = families.get_mut(&id) {
            family.family.members.push(member);
        }
    }
    for row in sqlx::query(STASH)
        .fetch_all(&mut *connection)
        .await
        .map_err(database("reading the family warehouses"))?
    {
        let id: i64 = row.try_get("family_id").map_err(database("reading a row"))?;
        let slot = small::<u16>(&row, "slot", "family_warehouse_items.slot")?;
        let text: String = row.try_get("snapshot").map_err(database("reading a row"))?;
        let item = snapshot_of(slot, &text)?;
        if let Some(family) = families.get_mut(&id) {
            family.stash.push(item);
        }
    }
    for row in sqlx::query(LOGS)
        .bind(LOADED_LOGS)
        .fetch_all(&mut *connection)
        .await
        .map_err(database("reading the family logs"))?
    {
        let id: i64 = row.try_get("family_id").map_err(database("reading a row"))?;
        let log = StoredFamilyLog {
            kind: row.try_get("kind").map_err(database("reading a row"))?,
            actor: row.try_get("actor").map_err(database("reading a row"))?,
            args: [
                row.try_get("arg1").map_err(database("reading a row"))?,
                row.try_get("arg2").map_err(database("reading a row"))?,
                row.try_get("arg3").map_err(database("reading a row"))?,
            ],
            at: rows::timestamp(&row, "at")?,
        };
        if let Some(family) = families.get_mut(&id) {
            family.logs.push(log);
        }
    }
    for row in sqlx::query(STASH_LOGS)
        .bind(LOADED_LOGS)
        .fetch_all(&mut *connection)
        .await
        .map_err(database("reading the warehouse logs"))?
    {
        let id: i64 = row.try_get("family_id").map_err(database("reading a row"))?;
        let kind: i16 = row.try_get("kind").map_err(database("reading a row"))?;
        let log = StoredStashLog {
            withdraw: kind == 1,
            actor: row.try_get("actor").map_err(database("reading a row"))?,
            vnum: rows::value::<i32, u32>(&row, "vnum", "family_warehouse_logs.vnum")?,
            amount: rows::value::<i32, u32>(&row, "amount", "family_warehouse_logs.amount")?,
            at: rows::timestamp(&row, "at")?,
        };
        if let Some(family) = families.get_mut(&id) {
            family.stash_logs.push(log);
        }
    }
    Ok(LoadedFamilyRows {
        families: families.into_values().collect(),
        next_id: u64::try_from(last).unwrap_or(0) + 1,
    })
}

/// The warehouse's escrow rows, by item (the realm audit's read, inside its snapshot).
pub(super) async fn escrow(connection: &mut PgConnection) -> Result<Vec<EscrowRow>, RepoError> {
    const SQL: &str = "SELECT slot, item_snapshot::text AS snapshot FROM family_warehouse_items ORDER BY item_id";
    let found = sqlx::query(SQL)
        .fetch_all(&mut *connection)
        .await
        .map_err(database("reading the family warehouses"))?;
    found
        .iter()
        .map(|row| {
            let slot = small::<u16>(row, "slot", "family_warehouse_items.slot")?;
            let text: String = row.try_get("snapshot").map_err(database("reading a row"))?;
            let item = snapshot_of(slot, &text)?;
            Ok(escrow_row(item.item.id, item.reference))
        })
        .collect()
}
