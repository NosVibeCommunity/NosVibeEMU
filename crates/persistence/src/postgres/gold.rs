//! The gold log on PostgreSQL (`gold_events`, migration 0006, D140), written inside a character's save, and the audit
//! read ([`crate::ItemRepository::audit`], D142).

use super::rows::{self, database, ts_column};
use crate::error::RepoError;
use crate::gold::{AuditData, NewGoldEvent};
use ids::CharacterId;
use sqlx::Row;
use sqlx::postgres::{PgConnection, PgRow};

/// Logs gold events of `character` (checked), each once by its key.
pub(super) async fn log(
    connection: &mut PgConnection,
    character: i64,
    events: &[NewGoldEvent],
) -> Result<(), RepoError> {
    const SQL: &str = concat!(
        "INSERT INTO gold_events (character_id, at, delta, balance, source, detail, save_version, seq) ",
        "SELECT $1, TIMESTAMPTZ 'epoch' + u.at, u.delta, u.balance, u.source, u.detail::jsonb, u.version, u.seq ",
        "FROM UNNEST($2::interval[], $3::bigint[], $4::bigint[], $5::text[], $6::text[], $7::bigint[], $8::bigint[]) ",
        "WITH ORDINALITY AS u(at, delta, balance, source, detail, version, seq, n) ",
        "ORDER BY u.n ",
        "ON CONFLICT ON CONSTRAINT gold_events_key DO NOTHING"
    );
    if events.is_empty() {
        return Ok(());
    }
    let unstorable = |column| move |_| RepoError::Unstorable { column };
    let mut at = Vec::with_capacity(events.len());
    let mut deltas = Vec::with_capacity(events.len());
    let mut balances = Vec::with_capacity(events.len());
    let mut sources = Vec::with_capacity(events.len());
    let mut details = Vec::with_capacity(events.len());
    let mut versions = Vec::with_capacity(events.len());
    let mut seqs = Vec::with_capacity(events.len());
    for event in events {
        at.push(rows::ts(event.at));
        deltas.push(event.delta);
        balances.push(i64::try_from(event.balance).map_err(unstorable("gold_events.balance"))?);
        sources.push(event.source.as_str());
        details.push(event.detail.as_deref());
        versions.push(i64::try_from(event.key.0).map_err(unstorable("gold_events.save_version"))?);
        seqs.push(i64::from(event.key.1));
    }
    sqlx::query(SQL)
        .bind(character)
        .bind(at)
        .bind(deltas)
        .bind(balances)
        .bind(sources)
        .bind(details)
        .bind(versions)
        .bind(seqs)
        .execute(connection)
        .await
        .map_err(database("logging gold events"))?;
    Ok(())
}

/// What an audit reads of the live character named `name`, in one repeatable-read transaction.
pub(super) async fn audit(connection: &mut PgConnection, name: &str) -> Result<Option<AuditData>, RepoError> {
    const CHARACTER: &str = concat!(
        "SELECT id, name, gold FROM characters ",
        "WHERE lower(name COLLATE \"C\") = lower($1 COLLATE \"C\") AND deleted_at IS NULL"
    );
    const GOLD: &str = concat!(
        "SELECT save_version, seq, ",
        ts_column!("at"),
        " AS at, delta, balance, source, detail::text AS detail FROM gold_events ",
        "WHERE character_id = $1 ORDER BY save_version, seq"
    );
    const ITEM_EVENTS: &str = concat!(
        "SELECT character_id, save_version, seq, ",
        ts_column!("at"),
        " AS at, kind, item_id, vnum, amount, source, detail::text AS detail FROM item_events ",
        "WHERE character_id = $1 ORDER BY save_version, seq"
    );
    let Some(row) = sqlx::query(CHARACTER)
        .bind(name)
        .fetch_optional(&mut *connection)
        .await
        .map_err(database("reading a character"))?
    else {
        return Ok(None);
    };
    let id: i64 = row.try_get("id").map_err(database("reading a row"))?;
    let character = CharacterId::new(rows::value::<i64, u64>(&row, "id", "characters.id")?);
    let gold_events = sqlx::query(GOLD)
        .bind(id)
        .fetch_all(&mut *connection)
        .await
        .map_err(database("reading gold events"))?
        .iter()
        .map(gold_event_from_row)
        .collect::<Result<_, _>>()?;
    let item_events = sqlx::query(ITEM_EVENTS)
        .bind(id)
        .fetch_all(&mut *connection)
        .await
        .map_err(database("reading item events"))?
        .iter()
        .map(|row| super::items::event_from_row(row).map(|stored| stored.event))
        .collect::<Result<_, _>>()?;
    let items = super::items::items_of(connection, &[id], false)
        .await?
        .into_iter()
        .map(|(_, item)| item)
        .collect();
    Ok(Some(AuditData {
        character,
        name: row.try_get("name").map_err(database("reading a row"))?,
        gold: rows::value::<i64, u64>(&row, "gold", "characters.gold")?,
        items,
        gold_events,
        item_events,
    }))
}

fn gold_event_from_row(row: &PgRow) -> Result<NewGoldEvent, RepoError> {
    Ok(NewGoldEvent {
        key: (
            rows::value::<i64, u64>(row, "save_version", "gold_events.save_version")?,
            rows::value::<i64, u32>(row, "seq", "gold_events.seq")?,
        ),
        at: rows::timestamp(row, "at")?,
        delta: row.try_get("delta").map_err(database("reading a row"))?,
        balance: rows::value::<i64, u64>(row, "balance", "gold_events.balance")?,
        source: row.try_get("source").map_err(database("reading a row"))?,
        detail: row.try_get("detail").map_err(database("reading a row"))?,
    })
}
