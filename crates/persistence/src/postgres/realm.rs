//! The realm's rows on PostgreSQL (migration 0007): a realm write inside a character's save or alone
//! ([`RealmRepository`]), and the realm audit's read ([`crate::ItemRepository::audit_realm`]).

use super::Database;
use super::rows::{self, database, db_id};
use crate::error::RepoError;
use crate::realm::{NamedRelation, RealmAuditData, RealmWrite, RelationRow, TransferEvent};
use crate::repository::{RealmRepository, RepoFuture};
use ids::{CharacterId, ItemInstanceId};
use sqlx::Row;
use sqlx::postgres::PgConnection;

/// Writes `write`'s rows inside the transaction of `connection` (checked).
pub(super) async fn apply(connection: &mut PgConnection, write: &RealmWrite) -> Result<(), RepoError> {
    const SET: &str = concat!(
        "INSERT INTO character_relations (character_id, related_character_id, relation_type) VALUES ($1, $2, $3) ",
        "ON CONFLICT (character_id, related_character_id) DO UPDATE SET relation_type = EXCLUDED.relation_type"
    );
    const CLEAR: &str = "DELETE FROM character_relations WHERE character_id = $1 AND related_character_id = $2";
    write.check_storable()?;
    match write {
        RealmWrite::None => Ok(()),
        RealmWrite::Family(write) => super::families::apply(connection, write).await,
        RealmWrite::Relations(changes) => {
            for change in changes {
                let unknown = || RepoError::Unstorable {
                    column: "character_relations.character_id",
                };
                let character = db_id(change.character.get()).ok_or_else(unknown)?;
                let related = db_id(change.related.get()).ok_or_else(unknown)?;
                let query = match change.relation {
                    Some(relation) => sqlx::query(SET).bind(character).bind(related).bind(relation),
                    None => sqlx::query(CLEAR).bind(character).bind(related),
                };
                query
                    .execute(&mut *connection)
                    .await
                    .map_err(|e| match rows::violation(&e) {
                        Some(rows::Violation::ForeignKey) => unknown(),
                        _ => database("writing relations")(e),
                    })?;
            }
            Ok(())
        }
    }
}

impl RealmRepository for Database {
    fn apply_realm(&self, write: RealmWrite) -> RepoFuture<'_, ()> {
        Box::pin(async move {
            let mut tx = self.pool().begin().await.map_err(database("starting a transaction"))?;
            apply(&mut tx, &write).await?;
            tx.commit().await.map_err(database("committing realm rows"))?;
            Ok(())
        })
    }

    fn relations(&self, character: CharacterId) -> RepoFuture<'_, Vec<RelationRow>> {
        Box::pin(async move {
            const SQL: &str = "SELECT related_character_id, relation_type FROM character_relations \
                               WHERE character_id = $1 ORDER BY related_character_id";
            let Some(id) = db_id(character.get()) else {
                return Ok(Vec::new());
            };
            let found = sqlx::query(SQL)
                .bind(id)
                .fetch_all(self.pool())
                .await
                .map_err(database("reading relations"))?;
            found
                .iter()
                .map(|row| {
                    Ok(RelationRow {
                        character,
                        related: CharacterId::new(rows::value::<i64, u64>(
                            row,
                            "related_character_id",
                            "character_relations.related_character_id",
                        )?),
                        relation: Some(row.try_get("relation_type").map_err(database("reading a row"))?),
                    })
                })
                .collect()
        })
    }

    fn named_relations(&self, character: CharacterId) -> RepoFuture<'_, Vec<NamedRelation>> {
        Box::pin(async move { named_relations(self.pool(), character).await })
    }

    fn families(&self) -> RepoFuture<'_, crate::family::LoadedFamilyRows> {
        Box::pin(async move {
            let mut tx = self.pool().begin().await.map_err(database("starting a transaction"))?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
                .execute(&mut *tx)
                .await
                .map_err(database("starting a snapshot"))?;
            let loaded = super::families::load(&mut tx).await?;
            tx.commit().await.map_err(database("ending a snapshot"))?;
            Ok(loaded)
        })
    }
}

/// The relations of a character with the related characters' names now (a join: never a stale copy).
pub(super) async fn named_relations(
    pool: &sqlx::PgPool,
    character: CharacterId,
) -> Result<Vec<NamedRelation>, RepoError> {
    const SQL: &str = "SELECT r.related_character_id, r.relation_type, c.name FROM character_relations r \
                       JOIN characters c ON c.id = r.related_character_id AND c.deleted_at IS NULL \
                       WHERE r.character_id = $1 ORDER BY r.related_character_id";
    let Some(id) = db_id(character.get()) else {
        return Ok(Vec::new());
    };
    let found = sqlx::query(SQL)
        .bind(id)
        .fetch_all(pool)
        .await
        .map_err(database("reading relations"))?;
    found
        .iter()
        .map(|row| {
            Ok(NamedRelation {
                related: CharacterId::new(rows::value::<i64, u64>(
                    row,
                    "related_character_id",
                    "character_relations.related_character_id",
                )?),
                relation: row.try_get("relation_type").map_err(database("reading a row"))?,
                name: row.try_get("name").map_err(database("reading a row"))?,
            })
        })
        .collect()
}

/// The realm audit's read, in one snapshot of the store (a repeatable-read transaction).
pub(super) async fn audit_realm(connection: &mut PgConnection) -> Result<RealmAuditData, RepoError> {
    const TRANSFERS: &str = "SELECT character_id, item_id, kind, detail::text AS detail, save_version, seq \
                             FROM item_events WHERE kind IN ('sent', 'received') \
                             ORDER BY item_id, save_version, seq, character_id";
    const STORED: &str = "SELECT id, character_id FROM items WHERE id = ANY($1) ORDER BY id";
    let found = sqlx::query(TRANSFERS)
        .fetch_all(&mut *connection)
        .await
        .map_err(database("reading the transfers"))?;
    let mut transfers = Vec::with_capacity(found.len());
    for row in &found {
        let kind: String = row.try_get("kind").map_err(database("reading a row"))?;
        let detail: Option<String> = row.try_get("detail").map_err(database("reading a row"))?;
        transfers.push(TransferEvent {
            character: CharacterId::new(rows::value::<i64, u64>(
                row,
                "character_id",
                "item_events.character_id",
            )?),
            item: ItemInstanceId::new(rows::value::<i64, u64>(row, "item_id", "item_events.item_id")?),
            received: kind == "received",
            key: (
                rows::value::<i64, u64>(row, "save_version", "item_events.save_version")?,
                rows::value::<i64, u32>(row, "seq", "item_events.seq")?,
            ),
            reference: TransferEvent::reference_of(detail.as_deref()),
        });
    }
    let mut ids: Vec<i64> = transfers
        .iter()
        .filter_map(|event| i64::try_from(event.item.get()).ok())
        .collect();
    ids.dedup();
    let stored = sqlx::query(STORED)
        .bind(&ids)
        .fetch_all(&mut *connection)
        .await
        .map_err(database("reading the transferred items"))?
        .iter()
        .map(|row| {
            Ok((
                ItemInstanceId::new(rows::value::<i64, u64>(row, "id", "items.id")?),
                CharacterId::new(rows::value::<i64, u64>(row, "character_id", "items.character_id")?),
            ))
        })
        .collect::<Result<Vec<_>, RepoError>>()?;
    let escrow = super::families::escrow(connection).await?;
    let mut stored = stored;
    let escrowed: Vec<i64> = escrow
        .iter()
        .filter_map(|row| i64::try_from(row.item.get()).ok())
        .collect();
    let also = sqlx::query(STORED)
        .bind(&escrowed)
        .fetch_all(&mut *connection)
        .await
        .map_err(database("reading the escrowed items"))?;
    for row in &also {
        let pair = (
            ItemInstanceId::new(rows::value::<i64, u64>(row, "id", "items.id")?),
            CharacterId::new(rows::value::<i64, u64>(row, "character_id", "items.character_id")?),
        );
        if !stored.contains(&pair) {
            stored.push(pair);
        }
    }
    stored.sort_unstable();
    Ok(RealmAuditData {
        transfers,
        stored,
        escrow,
    })
}
