//! The realm's rows on PostgreSQL (migration 0007): a realm write inside a character's save or alone
//! ([`RealmRepository`]), and the realm audit's read ([`crate::ItemRepository::audit_realm`]).

use super::Database;
use super::rows::{self, database, db_id};
use crate::bazaar::LoadedListing;
use crate::error::RepoError;
use crate::mail::{NewNote, NoteBox, NoteLimits, SendNoteError, StoredNote, StoredParcel};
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
        RealmWrite::MailParcelCreate(_) | RealmWrite::MailParcelClaim { .. } | RealmWrite::MailParcelDelete { .. } => {
            super::mail::apply(connection, write).await
        }
        RealmWrite::Family(write) => super::families::apply(connection, write).await,
        RealmWrite::BazaarList(row) => super::bazaar::insert(connection, row).await,
        RealmWrite::BazaarBuy {
            listing,
            version,
            amount,
            gold,
        } => super::bazaar::buy(connection, *listing, *version, *amount, *gold).await,
        RealmWrite::BazaarClaim {
            listing,
            seller,
            version,
        } => super::bazaar::claim(connection, *listing, *seller, *version).await,
        RealmWrite::BazaarMod {
            listing,
            seller,
            version,
            price,
        } => super::bazaar::modify(connection, *listing, *seller, *version, *price).await,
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

    fn send_note(&self, note: NewNote, limits: NoteLimits) -> RepoFuture<'_, StoredNote, SendNoteError> {
        Box::pin(async move { super::mail::send_note(self.pool(), note, limits).await })
    }

    fn notes(&self, character: CharacterId) -> RepoFuture<'_, Vec<StoredNote>> {
        Box::pin(async move { super::mail::notes(self.pool(), character).await })
    }

    fn open_note(&self, character: CharacterId, list: NoteBox, id: u64) -> RepoFuture<'_, Option<StoredNote>> {
        Box::pin(async move { super::mail::open_note(self.pool(), character, list, id).await })
    }

    fn delete_note(&self, character: CharacterId, list: NoteBox, id: u64) -> RepoFuture<'_, bool> {
        Box::pin(async move { super::mail::delete_note(self.pool(), character, list, id).await })
    }

    fn character_by_name<'a>(&'a self, name: &'a str) -> RepoFuture<'a, Option<(CharacterId, String)>> {
        Box::pin(async move {
            const SQL: &str = "SELECT id, name FROM characters WHERE lower(name) = lower($1) AND deleted_at IS NULL";
            let Some(row) = sqlx::query(SQL)
                .bind(name)
                .fetch_optional(self.pool())
                .await
                .map_err(database("finding a character by name"))?
            else {
                return Ok(None);
            };
            Ok(Some((
                CharacterId::new(rows::value::<i64, u64>(&row, "id", "characters.id")?),
                row.try_get("name").map_err(database("reading a row"))?,
            )))
        })
    }

    fn parcels(&self, character: CharacterId) -> RepoFuture<'_, Vec<StoredParcel>> {
        Box::pin(async move { super::mail::parcels(self.pool(), character).await })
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

    fn load_bazaar_listings(&self) -> RepoFuture<'_, Vec<LoadedListing>> {
        Box::pin(async move { super::bazaar::load(self.pool()).await })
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
    // Every escrow row: the active parcels (task 8.6), the family warehouse (task 8.5) and the bazaar's listings
    // (task 8.8), all in this snapshot.
    let mut escrow = super::mail::escrow(&mut *connection).await?;
    escrow.extend(super::families::escrow(&mut *connection).await?);
    let (listed, listings) = super::bazaar::audit(&mut *connection).await?;
    escrow.extend(listed);
    // The escrowed items too: one both stored and in escrow is a duplicate.
    let mut ids: Vec<i64> = transfers
        .iter()
        .map(|event| event.item)
        .chain(escrow.iter().map(|row| row.item))
        .filter_map(|item| i64::try_from(item.get()).ok())
        .collect();
    ids.sort_unstable();
    ids.dedup();
    let mut stored = sqlx::query(STORED)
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
    stored.sort_unstable();
    Ok(RealmAuditData {
        transfers,
        stored,
        escrow,
        listings,
    })
}
