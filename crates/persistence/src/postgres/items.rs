//! Items on PostgreSQL: the rows of a character's items, written inside its save's transaction, the item events, and
//! [`ItemRepository`].

use super::Database;
use super::rows::{self, Violation, database, ts_column};
use crate::error::RepoError;
use crate::gold::AuditData;
use crate::item::{
    self, IdRun, ItemEventKind, ItemPlace, ItemValues, NewItem, NewItemEvent, StoredItem, StoredItemEvent,
};
use crate::repository::{ItemRepository, RepoFuture};
use crate::time::Timestamp;
use ids::{CharacterId, ItemInstanceId, ItemVnum, Rarity};
use sqlx::Row;
use sqlx::postgres::types::PgInterval;
use sqlx::postgres::{PgConnection, PgRow};

/// The columns [`item_from_row`] reads (a macro, because `concat!` takes only literals).
macro_rules! item_columns {
    () => {
        concat!(
            "id, character_id, place, slot, vnum, amount, rarity, upgrade, bound_to, ",
            ts_column!("expires_at"),
            " AS expires_at, lines::text AS lines, lines_version"
        )
    };
}

fn item_from_row(row: &PgRow) -> Result<(CharacterId, StoredItem), RepoError> {
    let place: i16 = row.try_get("place").map_err(database("reading a row"))?;
    let slot: i16 = row.try_get("slot").map_err(database("reading a row"))?;
    let lines: Option<String> = row.try_get("lines").map_err(database("reading a row"))?;
    let lines_version: Option<i16> = row.try_get("lines_version").map_err(database("reading a row"))?;
    let bound_to: Option<i64> = row.try_get("bound_to").map_err(database("reading a row"))?;
    let character = CharacterId::new(rows::value::<i64, u64>(row, "character_id", "items.character_id")?);
    let item = StoredItem {
        id: ItemInstanceId::new(rows::value::<i64, u64>(row, "id", "items.id")?),
        place: ItemPlace::from_columns(place, slot).ok_or(RepoError::Corrupt { column: "items.place" })?,
        values: ItemValues {
            vnum: ItemVnum::new(rows::value::<i64, u32>(row, "vnum", "items.vnum")?),
            amount: rows::value::<i32, u16>(row, "amount", "items.amount")?,
            rarity: rows::parsed(row, "rarity", "items.rarity", |v: i16| {
                i8::try_from(v).ok().and_then(Rarity::new)
            })?,
            upgrade: rows::value::<i16, u8>(row, "upgrade", "items.upgrade")?,
            bound_to: bound_to
                .map(|id| u64::try_from(id).map(CharacterId::new))
                .transpose()
                .map_err(|_| RepoError::Corrupt {
                    column: "items.bound_to",
                })?,
            expires_at: rows::optional_timestamp(row, "expires_at")?,
            lines: item::lines_of(lines.as_deref(), lines_version)?,
        },
    };
    Ok((character, item))
}

/// The items of `characters` (every item, or only the worn ones), in character and place order.
pub(super) async fn items_of(
    connection: &mut PgConnection,
    characters: &[i64],
    worn_only: bool,
) -> Result<Vec<(CharacterId, StoredItem)>, RepoError> {
    if characters.is_empty() {
        return Ok(Vec::new());
    }
    const SQL: &str = concat!(
        "SELECT ",
        item_columns!(),
        " FROM items WHERE character_id = ANY($1) AND ($2 = FALSE OR place >= 100) ORDER BY character_id, place, slot"
    );
    let found = sqlx::query(SQL)
        .bind(characters)
        .bind(worn_only)
        .fetch_all(connection)
        .await
        .map_err(database("reading items"))?;
    found.iter().map(item_from_row).collect()
}

/// The `items` columns of a list of items, as arrays for `UNNEST`.
#[derive(Default)]
struct Columns {
    ids: Vec<i64>,
    places: Vec<i16>,
    slots: Vec<i16>,
    vnums: Vec<i64>,
    amounts: Vec<i32>,
    rarities: Vec<i16>,
    upgrades: Vec<i16>,
    bound_to: Vec<Option<i64>>,
    expires_at: Vec<Option<PgInterval>>,
    lines: Vec<Option<String>>,
    lines_versions: Vec<Option<i16>>,
}

impl Columns {
    fn push(&mut self, id: ItemInstanceId, place: ItemPlace, values: &ItemValues) -> Result<(), RepoError> {
        let (place, slot) = place.columns();
        let lines = item::lines_column(&values.lines)?;
        self.ids
            .push(i64::try_from(id.get()).map_err(|_| RepoError::Unstorable { column: "items.id" })?);
        self.places.push(place);
        self.slots.push(slot);
        self.vnums.push(i64::from(values.vnum.get()));
        self.amounts.push(i32::from(values.amount));
        self.rarities.push(i16::from(values.rarity.get()));
        self.upgrades.push(i16::from(values.upgrade));
        self.bound_to
            .push(values.bound_to.and_then(|c| i64::try_from(c.get()).ok()));
        self.expires_at.push(values.expires_at.map(rows::ts));
        self.lines_versions
            .push(lines.as_ref().map(|_| item::ItemLines::VERSION));
        self.lines.push(lines);
        Ok(())
    }
}

/// The insert of [`Columns`] for character `$1`; an existing row with the number (an item of this character) is
/// updated in place, and only when a value changed, so an unchanged item writes nothing.
const UPSERT: &str = concat!(
    "INSERT INTO items (id, character_id, place, slot, vnum, amount, rarity, upgrade, bound_to, expires_at, lines, ",
    "lines_version) ",
    "SELECT u.id, $1, u.place, u.slot, u.vnum, u.amount, u.rarity, u.upgrade, u.bound_to, ",
    "TIMESTAMPTZ 'epoch' + u.expires, u.lines::jsonb, u.lines_version ",
    "FROM UNNEST($2::bigint[], $3::smallint[], $4::smallint[], $5::bigint[], $6::integer[], $7::smallint[], ",
    "$8::smallint[], $9::bigint[], $10::interval[], $11::text[], $12::smallint[]) ",
    "AS u(id, place, slot, vnum, amount, rarity, upgrade, bound_to, expires, lines, lines_version) ",
    "ON CONFLICT (id) DO UPDATE SET place = EXCLUDED.place, slot = EXCLUDED.slot, vnum = EXCLUDED.vnum, ",
    "amount = EXCLUDED.amount, rarity = EXCLUDED.rarity, upgrade = EXCLUDED.upgrade, bound_to = EXCLUDED.bound_to, ",
    "expires_at = EXCLUDED.expires_at, lines = EXCLUDED.lines, lines_version = EXCLUDED.lines_version ",
    "WHERE items.character_id = EXCLUDED.character_id AND (items.place, items.slot, items.vnum, items.amount, ",
    "items.rarity, items.upgrade, items.bound_to, items.expires_at, items.lines, items.lines_version) ",
    "IS DISTINCT FROM (EXCLUDED.place, EXCLUDED.slot, EXCLUDED.vnum, EXCLUDED.amount, EXCLUDED.rarity, ",
    "EXCLUDED.upgrade, EXCLUDED.bound_to, EXCLUDED.expires_at, EXCLUDED.lines, EXCLUDED.lines_version)"
);

/// Writes [`Columns`] for `character`.
async fn upsert(connection: &mut PgConnection, character: i64, columns: Columns) -> Result<(), RepoError> {
    sqlx::query(UPSERT)
        .bind(character)
        .bind(columns.ids)
        .bind(columns.places)
        .bind(columns.slots)
        .bind(columns.vnums)
        .bind(columns.amounts)
        .bind(columns.rarities)
        .bind(columns.upgrades)
        .bind(columns.bound_to)
        .bind(columns.expires_at)
        .bind(columns.lines)
        .bind(columns.lines_versions)
        .execute(connection)
        .await
        .map_err(|e| match rows::violation(&e) {
            // The owner is the character being written (its row is locked): the binding is what refers to nothing.
            Some(Violation::ForeignKey) => RepoError::Unstorable {
                column: "items.bound_to",
            },
            Some(Violation::Unique(_)) => RepoError::Unstorable { column: "items.place" },
            _ => database("writing items")(e),
        })?;
    Ok(())
}

/// Stores the items of a new character (checked), numbered from the sequence in the order given; their numbers.
pub(super) async fn insert_new(
    connection: &mut PgConnection,
    character: i64,
    items: &[NewItem],
) -> Result<Vec<ItemInstanceId>, RepoError> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let count = i32::try_from(items.len()).map_err(|_| RepoError::Unstorable { column: "items.id" })?;
    let ids = next_ids(connection, count).await?;
    let mut columns = Columns::default();
    for (item, &id) in items.iter().zip(&ids) {
        columns.push(id, item.place, &item.values)?;
    }
    upsert(connection, character, columns).await?;
    Ok(ids)
}

/// `count` numbers of the item sequence, ascending.
async fn next_ids(connection: &mut PgConnection, count: i32) -> Result<Vec<ItemInstanceId>, RepoError> {
    const SQL: &str = "SELECT nextval('item_ids') AS id FROM generate_series(1, $1)";
    let found = sqlx::query(SQL)
        .bind(count)
        .fetch_all(connection)
        .await
        .map_err(database("taking item numbers"))?;
    let mut ids = found
        .iter()
        .map(|row| rows::value::<i64, u64>(row, "id", "items.id").map(ItemInstanceId::new))
        .collect::<Result<Vec<_>, _>>()?;
    ids.sort_unstable();
    Ok(ids)
}

/// Replaces the rows of `character`'s items with `items` (checked: no number or place twice), inside the save's
/// transaction: the rows not among them are deleted, the others written. An item that belongs to another character
/// is refused ([`RepoError::Unstorable`] `items.id`): a bug, never a transfer (a transfer is a joint save,
/// [`replace_all`]).
pub(super) async fn replace(
    connection: &mut PgConnection,
    character: i64,
    items: &[StoredItem],
) -> Result<(), RepoError> {
    replace_all(connection, &[(character, items)]).await
}

/// [`replace`] for every character of a joint save (D156): **every** character's deletes run before **any** write, so
/// an item one character gives (its row deleted) is written for the other with its number.
///
/// The owners are checked after the upserts, not before: an upsert waits for any concurrent transaction that wrote
/// one of these numbers and then skips a row of another character, and the check (a later statement, so it sees that
/// transaction's commit) finds it. Two saves carrying the same new number thus never both commit: the loser is refused
/// and its transaction rolls back with its version and events.
pub(super) async fn replace_all(
    connection: &mut PgConnection,
    parts: &[(i64, &[StoredItem])],
) -> Result<(), RepoError> {
    const DELETE: &str = "DELETE FROM items WHERE character_id = $1 AND NOT (id = ANY($2))";
    const FOREIGN: &str = "SELECT EXISTS (SELECT 1 FROM items WHERE id = ANY($2) AND character_id <> $1) AS foreign";
    let mut written = Vec::with_capacity(parts.len());
    for &(character, items) in parts {
        let mut columns = Columns::default();
        for item in items {
            columns.push(item.id, item.place, &item.values)?;
        }
        sqlx::query(DELETE)
            .bind(character)
            .bind(&columns.ids)
            .execute(&mut *connection)
            .await
            .map_err(database("deleting items"))?;
        written.push((character, columns));
    }
    for (character, columns) in written {
        if columns.ids.is_empty() {
            continue;
        }
        let ids = columns.ids.clone();
        upsert(connection, character, columns).await?;
        let row = sqlx::query(FOREIGN)
            .bind(character)
            .bind(&ids)
            .fetch_one(&mut *connection)
            .await
            .map_err(database("checking item owners"))?;
        let foreign: bool = row.try_get("foreign").map_err(database("reading a row"))?;
        if foreign {
            return Err(RepoError::Unstorable { column: "items.id" });
        }
    }
    Ok(())
}

/// Logs item events of `character` (checked), each once by its key.
pub(super) async fn log(
    connection: &mut PgConnection,
    character: i64,
    events: &[NewItemEvent],
) -> Result<(), RepoError> {
    const SQL: &str = concat!(
        "INSERT INTO item_events (at, item_id, character_id, kind, source, vnum, amount, detail, save_version, seq) ",
        "SELECT TIMESTAMPTZ 'epoch' + u.at, u.item, $1, u.kind, u.source, u.vnum, u.amount, u.detail::jsonb, ",
        "u.version, u.seq ",
        "FROM UNNEST($2::interval[], $3::bigint[], $4::text[], $5::text[], $6::bigint[], $7::integer[], $8::text[], ",
        "$9::bigint[], $10::bigint[]) WITH ORDINALITY AS u(at, item, kind, source, vnum, amount, detail, version, seq, n) ",
        "ORDER BY u.n ",
        "ON CONFLICT ON CONSTRAINT item_events_key DO NOTHING"
    );
    if events.is_empty() {
        return Ok(());
    }
    let unstorable = |column| move |_| RepoError::Unstorable { column };
    let mut at = Vec::with_capacity(events.len());
    let mut items = Vec::with_capacity(events.len());
    let mut kinds = Vec::with_capacity(events.len());
    let mut sources = Vec::with_capacity(events.len());
    let mut vnums = Vec::with_capacity(events.len());
    let mut amounts = Vec::with_capacity(events.len());
    let mut details = Vec::with_capacity(events.len());
    let mut versions = Vec::with_capacity(events.len());
    let mut seqs = Vec::with_capacity(events.len());
    for event in events {
        at.push(rows::ts(event.at));
        items.push(
            event
                .item
                .map(|item| i64::try_from(item.get()))
                .transpose()
                .map_err(unstorable("item_events.item_id"))?,
        );
        kinds.push(event.kind.name());
        sources.push(event.source.as_str());
        vnums.push(i64::from(event.vnum.get()));
        amounts.push(i32::from(event.amount));
        details.push(event.detail.as_deref());
        versions.push(i64::try_from(event.key.0).map_err(unstorable("item_events.save_version"))?);
        seqs.push(i64::from(event.key.1));
    }
    sqlx::query(SQL)
        .bind(character)
        .bind(at)
        .bind(items)
        .bind(kinds)
        .bind(sources)
        .bind(vnums)
        .bind(amounts)
        .bind(details)
        .bind(versions)
        .bind(seqs)
        .execute(connection)
        .await
        .map_err(database("logging item events"))?;
    Ok(())
}

/// The created events of a new character's items, numbered `ids`, by `source` at `at` (key version 0).
pub(super) fn created(items: &[NewItem], ids: &[ItemInstanceId], source: &str, at: Timestamp) -> Vec<NewItemEvent> {
    (0u32..)
        .zip(items.iter().zip(ids))
        .map(|(seq, (item, &id))| NewItemEvent {
            key: (0, seq),
            at,
            kind: ItemEventKind::Created,
            item: Some(id),
            vnum: item.values.vnum,
            amount: item.values.amount,
            source: source.to_owned(),
            detail: None,
        })
        .collect()
}

/// Consecutive numbers as runs.
fn runs(ids: &[ItemInstanceId]) -> Vec<IdRun> {
    let mut runs: Vec<IdRun> = Vec::new();
    for &id in ids {
        match runs.last_mut() {
            Some(run) if run.first.get() + u64::from(run.count) == id.get() => run.count += 1,
            _ => runs.push(IdRun { first: id, count: 1 }),
        }
    }
    runs
}

impl ItemRepository for Database {
    fn reserve_item_ids(&self, count: u32) -> RepoFuture<'_, Vec<IdRun>> {
        Box::pin(async move {
            if count == 0 {
                return Ok(Vec::new());
            }
            let count = i32::try_from(count).map_err(|_| RepoError::Unstorable { column: "items.id" })?;
            let mut connection = self.pool().acquire().await.map_err(database("taking a connection"))?;
            let ids = next_ids(&mut connection, count).await?;
            Ok(runs(&ids))
        })
    }

    fn count_by_vnum<'a>(&'a self, vnums: &'a [ItemVnum]) -> RepoFuture<'a, Vec<(ItemVnum, u64)>> {
        Box::pin(async move {
            // The items of live characters, and those in escrow (R1-20): a live family's warehouse, a parcel neither
            // claimed nor deleted of a live receiver, a bazaar listing (every row is one not yet claimed; the realm
            // loads it whoever its seller is, so a buyer can still take its item).
            const SQL: &str = "SELECT vnum, sum(n)::bigint AS items FROM (\
                               SELECT i.vnum::bigint AS vnum, count(*) AS n FROM items i \
                               JOIN characters c ON c.id = i.character_id \
                               WHERE c.deleted_at IS NULL AND i.vnum = ANY($1) GROUP BY 1 \
                               UNION ALL SELECT (s.item_snapshot->>'vnum')::bigint, count(*) \
                               FROM family_warehouse_items s JOIN families f ON f.id = s.family_id \
                               WHERE f.deleted_at IS NULL AND (s.item_snapshot->>'vnum')::bigint = ANY($1) GROUP BY 1 \
                               UNION ALL SELECT (p.item_snapshot->>'vnum')::bigint, count(*) \
                               FROM mail_parcels p JOIN characters r ON r.id = p.receiver_id \
                               WHERE p.claimed_at IS NULL AND p.deleted_at IS NULL AND r.deleted_at IS NULL \
                               AND (p.item_snapshot->>'vnum')::bigint = ANY($1) GROUP BY 1 \
                               UNION ALL SELECT (l.item_snapshot->>'vnum')::bigint, count(*) \
                               FROM bazaar_listings l WHERE (l.item_snapshot->>'vnum')::bigint = ANY($1) GROUP BY 1\
                               ) x GROUP BY vnum ORDER BY vnum";
            if vnums.is_empty() {
                return Ok(Vec::new());
            }
            let vnums: Vec<i64> = vnums.iter().map(|vnum| i64::from(vnum.get())).collect();
            let found = sqlx::query(SQL)
                .bind(vnums)
                .fetch_all(self.pool())
                .await
                .map_err(database("counting items"))?;
            found
                .iter()
                .map(|row| {
                    Ok((
                        ItemVnum::new(rows::value::<i64, u32>(row, "vnum", "items.vnum")?),
                        rows::value::<i64, u64>(row, "items", "items.count")?,
                    ))
                })
                .collect()
        })
    }

    fn item_events(&self, item: ItemInstanceId) -> RepoFuture<'_, Vec<StoredItemEvent>> {
        Box::pin(async move {
            const SQL: &str = concat!(
                "SELECT character_id, save_version, seq, ",
                ts_column!("at"),
                " AS at, kind, item_id, vnum, amount, source, detail::text AS detail FROM item_events ",
                "WHERE item_id = $1 ORDER BY id"
            );
            let Some(item) = rows::db_id(item.get()) else {
                return Ok(Vec::new());
            };
            let found = sqlx::query(SQL)
                .bind(item)
                .fetch_all(self.pool())
                .await
                .map_err(database("reading item events"))?;
            found.iter().map(event_from_row).collect()
        })
    }

    fn audit<'a>(&'a self, name: &'a str) -> RepoFuture<'a, Option<AuditData>> {
        Box::pin(async move {
            // One snapshot of the store: a save landing meanwhile is wholly in it or wholly not.
            let mut tx = self.pool().begin().await.map_err(database("starting a transaction"))?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
                .execute(&mut *tx)
                .await
                .map_err(database("starting an audit"))?;
            let data = super::gold::audit(&mut tx, name).await?;
            tx.commit().await.map_err(database("ending an audit"))?;
            Ok(data)
        })
    }

    fn audit_realm(&self) -> RepoFuture<'_, crate::realm::RealmAuditData> {
        Box::pin(async move {
            // One snapshot of the store, as an audit.
            let mut tx = self.pool().begin().await.map_err(database("starting a transaction"))?;
            sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
                .execute(&mut *tx)
                .await
                .map_err(database("starting an audit"))?;
            let data = super::realm::audit_realm(&mut tx).await?;
            tx.commit().await.map_err(database("ending an audit"))?;
            Ok(data)
        })
    }

    fn tattoo_events(&self, character: CharacterId) -> RepoFuture<'_, Vec<StoredItemEvent>> {
        Box::pin(async move {
            // `item_events_key` starts with the character: its index serves this.
            const SQL: &str = concat!(
                "SELECT character_id, save_version, seq, ",
                ts_column!("at"),
                " AS at, kind, item_id, vnum, amount, source, detail::text AS detail FROM item_events ",
                "WHERE character_id = $1 AND kind = 'tattoo' ORDER BY id"
            );
            let Some(character) = rows::db_id(character.get()) else {
                return Ok(Vec::new());
            };
            let found = sqlx::query(SQL)
                .bind(character)
                .fetch_all(self.pool())
                .await
                .map_err(database("reading tattoo events"))?;
            found.iter().map(event_from_row).collect()
        })
    }
}

/// A stored item event of a row of `item_events`.
pub(super) fn event_from_row(row: &PgRow) -> Result<StoredItemEvent, RepoError> {
    let item: Option<i64> = row.try_get("item_id").map_err(database("reading a row"))?;
    Ok(StoredItemEvent {
        character: CharacterId::new(rows::value::<i64, u64>(
            row,
            "character_id",
            "item_events.character_id",
        )?),
        event: NewItemEvent {
            key: (
                rows::value::<i64, u64>(row, "save_version", "item_events.save_version")?,
                rows::value::<i64, u32>(row, "seq", "item_events.seq")?,
            ),
            at: rows::timestamp(row, "at")?,
            kind: rows::parsed(row, "kind", "item_events.kind", |text: &str| {
                ItemEventKind::from_name(text)
            })?,
            item: item
                .map(|id| u64::try_from(id).map(ItemInstanceId::new))
                .transpose()
                .map_err(|_| RepoError::Corrupt {
                    column: "item_events.item_id",
                })?,
            vnum: ItemVnum::new(rows::value::<i64, u32>(row, "vnum", "item_events.vnum")?),
            amount: rows::value::<i32, u16>(row, "amount", "item_events.amount")?,
            source: row.try_get("source").map_err(database("reading a row"))?,
            detail: row.try_get("detail").map_err(database("reading a row"))?,
        },
    })
}
