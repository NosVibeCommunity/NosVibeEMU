//! Mail on PostgreSQL (migration 0009, `crate::mail`): the notes the realm's write-behind sends, reads and deletes,
//! the parcels' rows written with a character's save, and the parcels in escrow for the realm audit.

use super::rows::{self, database, db_id, ts, ts_column, ts_param};
use crate::error::RepoError;
use crate::mail::{NewNote, NoteBox, NoteLimits, NoteLook, ParcelItem, SendNoteError, StoredNote, StoredParcel};
use crate::realm::{EscrowRow, RealmWrite};
use ids::{CharacterId, ItemInstanceId};
use sqlx::Row;
use sqlx::postgres::{PgConnection, PgPool, PgRow};

/// A note with both names now (`n` the note, `s` the sender, `r` the receiver), then `$where`.
macro_rules! note_select {
    ($where:literal) => {
        concat!(
            "SELECT n.id, n.sender_id, n.receiver_id, s.name AS sender_name, r.name AS receiver_name, n.title, ",
            "n.message, n.sender_look::text AS sender_look, n.is_opened, ",
            ts_column!("n.sent_at"),
            " AS sent_at FROM mail_notes n JOIN characters s ON s.id = n.sender_id ",
            "JOIN characters r ON r.id = n.receiver_id ",
            $where
        )
    };
}

/// A note in a character's inbox, on `$1` (the note) and `$2` (the character).
macro_rules! in_inbox {
    () => {
        "id = $1 AND receiver_id = $2 AND NOT deleted_by_receiver"
    };
}

/// A note in a character's outbox, as [`in_inbox`].
macro_rules! in_outbox {
    () => {
        "id = $1 AND sender_id = $2 AND NOT deleted_by_sender"
    };
}

fn note_of(row: &PgRow) -> Result<StoredNote, RepoError> {
    let look: String = row.try_get("sender_look").map_err(database("reading a row"))?;
    Ok(StoredNote {
        id: rows::value::<i64, u64>(row, "id", "mail_notes.id")?,
        sender: CharacterId::new(rows::value::<i64, u64>(row, "sender_id", "mail_notes.sender_id")?),
        receiver: CharacterId::new(rows::value::<i64, u64>(row, "receiver_id", "mail_notes.receiver_id")?),
        sender_name: row.try_get("sender_name").map_err(database("reading a row"))?,
        receiver_name: row.try_get("receiver_name").map_err(database("reading a row"))?,
        title: row.try_get("title").map_err(database("reading a row"))?,
        message: row.try_get("message").map_err(database("reading a row"))?,
        look: serde_json::from_str::<NoteLook>(&look).map_err(|_| RepoError::Corrupt {
            column: "mail_notes.sender_look",
        })?,
        opened: row.try_get("is_opened").map_err(database("reading a row"))?,
        sent_at: rows::timestamp(row, "sent_at")?,
    })
}

/// Sends a note in one transaction: the receiver found, the blacklist and the limits checked, the row written. The
/// sender's and the receiver's rows are locked in ascending order, so two notes between the same pair never deadlock
/// and their counts never race.
pub(super) async fn send_note(pool: &PgPool, note: NewNote, limits: NoteLimits) -> Result<StoredNote, SendNoteError> {
    const FIND: &str = "SELECT id FROM characters WHERE lower(name) = lower($1) AND deleted_at IS NULL";
    const LOCK: &str = "SELECT id FROM characters WHERE id = ANY($1) AND deleted_at IS NULL ORDER BY id FOR UPDATE";
    const BLACKLISTED: &str = "SELECT 1 FROM character_relations \
                               WHERE character_id = $1 AND related_character_id = $2 AND relation_type = -1";
    const INBOX: &str = "SELECT count(*) FROM mail_notes WHERE receiver_id = $1 AND NOT deleted_by_receiver";
    const OUTBOX: &str = "SELECT count(*) FROM mail_notes WHERE sender_id = $1 AND NOT deleted_by_sender";
    const INSERT: &str = concat!(
        "INSERT INTO mail_notes (sender_id, receiver_id, title, message, sender_look, sent_at) ",
        "VALUES ($1, $2, $3, $4, $5::jsonb, ",
        ts_param!(6),
        ") RETURNING id"
    );
    crate::mail::check_note(&note)?;
    let sender = db_id(note.sender.get()).ok_or(RepoError::Unstorable {
        column: "mail_notes.sender_id",
    })?;
    let look = serde_json::to_string(&note.look).map_err(|_| RepoError::Unstorable {
        column: "mail_notes.sender_look",
    })?;
    let mut tx = pool.begin().await.map_err(database("starting a transaction"))?;
    let receiver: i64 = sqlx::query(FIND)
        .bind(&note.receiver_name)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database("finding a note's receiver"))?
        .ok_or(SendNoteError::NotFound)?
        .try_get("id")
        .map_err(database("reading a row"))?;
    if receiver == sender {
        return Err(SendNoteError::ToSelf);
    }
    let locked = sqlx::query(LOCK)
        .bind([sender, receiver].as_slice())
        .fetch_all(&mut *tx)
        .await
        .map_err(database("locking a note's characters"))?;
    if locked.len() != 2 {
        // The sender is no live character (or the receiver was deleted meanwhile).
        return Err(RepoError::Unstorable {
            column: "mail_notes.sender_id",
        }
        .into());
    }
    if limits.block_blacklisted
        && sqlx::query(BLACKLISTED)
            .bind(receiver)
            .bind(sender)
            .fetch_optional(&mut *tx)
            .await
            .map_err(database("reading a blacklist"))?
            .is_some()
    {
        return Err(SendNoteError::Blacklisted);
    }
    let inbox: i64 = sqlx::query_scalar(INBOX)
        .bind(receiver)
        .fetch_one(&mut *tx)
        .await
        .map_err(database("counting an inbox"))?;
    if inbox >= i64::from(limits.max_inbox) {
        return Err(SendNoteError::InboxFull);
    }
    let outbox: i64 = sqlx::query_scalar(OUTBOX)
        .bind(sender)
        .fetch_one(&mut *tx)
        .await
        .map_err(database("counting an outbox"))?;
    if outbox >= i64::from(limits.max_outbox) {
        return Err(SendNoteError::OutboxFull);
    }
    let id: i64 = sqlx::query_scalar(INSERT)
        .bind(sender)
        .bind(receiver)
        .bind(&note.title)
        .bind(&note.message)
        .bind(&look)
        .bind(ts(note.sent_at))
        .fetch_one(&mut *tx)
        .await
        .map_err(database("writing a note"))?;
    let stored = read_note(&mut tx, id).await?.ok_or(RepoError::Corrupt {
        column: "mail_notes.id",
    })?;
    tx.commit().await.map_err(database("committing a note"))?;
    Ok(stored)
}

async fn read_note(connection: &mut PgConnection, id: i64) -> Result<Option<StoredNote>, RepoError> {
    sqlx::query(note_select!("WHERE n.id = $1"))
        .bind(id)
        .fetch_optional(&mut *connection)
        .await
        .map_err(database("reading a note"))?
        .as_ref()
        .map(note_of)
        .transpose()
}

/// The notes of a character it did not delete, by date then number.
pub(super) async fn notes(pool: &PgPool, character: CharacterId) -> Result<Vec<StoredNote>, RepoError> {
    let Some(id) = db_id(character.get()) else {
        return Ok(Vec::new());
    };
    const SQL: &str = note_select!(
        "WHERE (n.receiver_id = $1 AND NOT n.deleted_by_receiver) OR (n.sender_id = $1 AND NOT n.deleted_by_sender) \
         ORDER BY n.sent_at, n.id"
    );
    sqlx::query(SQL)
        .bind(id)
        .fetch_all(pool)
        .await
        .map_err(database("reading notes"))?
        .iter()
        .map(note_of)
        .collect()
}

/// Opens a note: marked opened when the reader is its receiver.
pub(super) async fn open_note(
    pool: &PgPool,
    character: CharacterId,
    list: NoteBox,
    id: u64,
) -> Result<Option<StoredNote>, RepoError> {
    let (Some(note), Some(character)) = (db_id(id), db_id(character.get())) else {
        return Ok(None);
    };
    let mut tx = pool.begin().await.map_err(database("starting a transaction"))?;
    let sql = match list {
        NoteBox::Inbox => concat!(
            "UPDATE mail_notes SET is_opened = TRUE WHERE ",
            in_inbox!(),
            " RETURNING id"
        ),
        NoteBox::Outbox => concat!("SELECT id FROM mail_notes WHERE ", in_outbox!()),
    };
    let found = sqlx::query(sql)
        .bind(note)
        .bind(character)
        .fetch_optional(&mut *tx)
        .await
        .map_err(database("opening a note"))?;
    if found.is_none() {
        return Ok(None);
    }
    let stored = read_note(&mut tx, note).await?;
    tx.commit().await.map_err(database("committing a note"))?;
    Ok(stored)
}

/// Deletes a note for one side; the row goes when both sides deleted it.
pub(super) async fn delete_note(
    pool: &PgPool,
    character: CharacterId,
    list: NoteBox,
    id: u64,
) -> Result<bool, RepoError> {
    let (Some(note), Some(character)) = (db_id(id), db_id(character.get())) else {
        return Ok(false);
    };
    let (remove, mark) = match list {
        NoteBox::Inbox => (
            concat!("DELETE FROM mail_notes WHERE ", in_inbox!(), " AND deleted_by_sender"),
            concat!("UPDATE mail_notes SET deleted_by_receiver = TRUE WHERE ", in_inbox!()),
        ),
        NoteBox::Outbox => (
            concat!(
                "DELETE FROM mail_notes WHERE ",
                in_outbox!(),
                " AND deleted_by_receiver"
            ),
            concat!("UPDATE mail_notes SET deleted_by_sender = TRUE WHERE ", in_outbox!()),
        ),
    };
    let mut tx = pool.begin().await.map_err(database("starting a transaction"))?;
    // The other side deleted it already: the row goes (never both flags set, the table's check).
    let removed = sqlx::query(remove)
        .bind(note)
        .bind(character)
        .execute(&mut *tx)
        .await
        .map_err(database("deleting a note"))?
        .rows_affected();
    let marked = if removed == 0 {
        sqlx::query(mark)
            .bind(note)
            .bind(character)
            .execute(&mut *tx)
            .await
            .map_err(database("deleting a note"))?
            .rows_affected()
    } else {
        0
    };
    tx.commit().await.map_err(database("committing a note"))?;
    Ok(removed + marked > 0)
}

fn parcel_of(row: &PgRow) -> Result<StoredParcel, RepoError> {
    let snapshot: String = row.try_get("item_snapshot").map_err(database("reading a row"))?;
    Ok(StoredParcel {
        id: rows::value::<i64, u64>(row, "id", "mail_parcels.id")?,
        receiver: CharacterId::new(rows::value::<i64, u64>(row, "receiver_id", "mail_parcels.receiver_id")?),
        sender_name: row.try_get("sender_name").map_err(database("reading a row"))?,
        gift_type: rows::value::<i16, u8>(row, "gift_type", "mail_parcels.gift_type")?,
        item: ParcelItem::from_json(&snapshot)?,
        created_at: rows::timestamp(row, "created_at")?,
    })
}

/// The active parcels of a character, by date then number.
pub(super) async fn parcels(pool: &PgPool, character: CharacterId) -> Result<Vec<StoredParcel>, RepoError> {
    let Some(id) = db_id(character.get()) else {
        return Ok(Vec::new());
    };
    const SQL: &str = concat!(
        "SELECT id, receiver_id, sender_name, gift_type, item_snapshot::text AS item_snapshot, ",
        ts_column!("created_at"),
        " AS created_at FROM mail_parcels WHERE receiver_id = $1 AND claimed_at IS NULL AND deleted_at IS NULL ",
        "ORDER BY created_at, id"
    );
    sqlx::query(SQL)
        .bind(id)
        .fetch_all(pool)
        .await
        .map_err(database("reading parcels"))?
        .iter()
        .map(parcel_of)
        .collect()
}

/// Writes a mail write's rows inside the transaction of `connection` (checked by the caller).
pub(super) async fn apply(connection: &mut PgConnection, write: &RealmWrite) -> Result<(), RepoError> {
    // For a live receiver: insert active parcel with `FOR SHARE` on the receiver row so a concurrent deletion waits
    // and settles it. For a receiver already soft-deleted between lookup and commit: settle it immediately inside this
    // same transaction (deleted_at = created_at + received/destroyed audit events) so the sender's save never stalls
    // and no parcel is stranded in escrow.
    const CREATE: &str = concat!(
        "INSERT INTO mail_parcels (id, receiver_id, sender_name, gift_type, item_id, item_snapshot, created_at) ",
        "SELECT $1, c.id, $3, $4, $5, $6::jsonb, ",
        ts_param!(7),
        " FROM (SELECT id FROM characters WHERE id = $2 AND deleted_at IS NULL FOR SHARE) AS c"
    );
    const CREATE_DELETED: &str = concat!(
        "INSERT INTO mail_parcels (id, receiver_id, sender_name, gift_type, item_id, item_snapshot, created_at, deleted_at) ",
        "VALUES ($1, $2, $3, $4, $5, $6::jsonb, ",
        ts_param!(7),
        ", ",
        ts_param!(7),
        ")"
    );
    const BUMP_DELETED: &str = "UPDATE characters SET save_version = save_version + 1 WHERE id = $1 AND deleted_at IS NOT NULL RETURNING save_version";
    let unstorable = |column| RepoError::Unstorable { column };
    match write {
        RealmWrite::MailParcelCreate(parcel) => {
            let id = db_id(parcel.id).ok_or_else(|| unstorable("mail_parcels.id"))?;
            let receiver = db_id(parcel.receiver.get()).ok_or_else(|| unstorable("mail_parcels.receiver_id"))?;
            let item = db_id(parcel.item.id.get()).ok_or_else(|| unstorable("mail_parcels.item_id"))?;
            let json = parcel.item.to_json()?;
            let made = sqlx::query(CREATE)
                .bind(id)
                .bind(receiver)
                .bind(&parcel.sender_name)
                .bind(i16::from(parcel.gift_type))
                .bind(item)
                .bind(&json)
                .bind(ts(parcel.created_at))
                .execute(&mut *connection)
                .await
                .map_err(|e| match rows::violation(&e) {
                    Some(rows::Violation::ForeignKey) => unstorable("mail_parcels.receiver_id"),
                    Some(rows::Violation::Unique(_)) => unstorable("mail_parcels.item_id"),
                    None => database("writing a parcel")(e),
                })?
                .rows_affected();
            if made == 1 {
                return Ok(());
            }
            // Receiver was not live: if soft-deleted concurrently, settle the parcel immediately in this transaction
            // rather than rejecting and parking the sender's save; if no row exists at all, refuse as unstorable.
            let deleted_row = sqlx::query(BUMP_DELETED)
                .bind(receiver)
                .fetch_optional(&mut *connection)
                .await
                .map_err(database("checking deleted parcel receiver"))?;
            let Some(deleted_row) = deleted_row else {
                return Err(unstorable("mail_parcels.receiver_id"));
            };
            let version = rows::value::<i64, u64>(&deleted_row, "save_version", "characters.save_version")?;
            sqlx::query(CREATE_DELETED)
                .bind(id)
                .bind(receiver)
                .bind(&parcel.sender_name)
                .bind(i16::from(parcel.gift_type))
                .bind(item)
                .bind(&json)
                .bind(ts(parcel.created_at))
                .execute(&mut *connection)
                .await
                .map_err(|e| match rows::violation(&e) {
                    Some(rows::Violation::ForeignKey) => unstorable("mail_parcels.receiver_id"),
                    Some(rows::Violation::Unique(_)) => unstorable("mail_parcels.item_id"),
                    None => database("writing a settled parcel")(e),
                })?;
            let events =
                crate::mail::deleted_parcel_events(&[(parcel.id, parcel.item.clone())], version, parcel.created_at);
            super::items::log(connection, receiver, &events).await
        }
        RealmWrite::MailParcelClaim {
            parcel,
            receiver,
            item,
            at,
        }
        | RealmWrite::MailParcelDelete {
            parcel,
            receiver,
            item,
            at,
        } => {
            let sql = if matches!(write, RealmWrite::MailParcelClaim { .. }) {
                concat!(
                    "UPDATE mail_parcels SET claimed_at = ",
                    ts_param!(4),
                    " WHERE id = $1 AND receiver_id = $2 AND item_id = $3 AND claimed_at IS NULL AND deleted_at IS NULL"
                )
            } else {
                concat!(
                    "UPDATE mail_parcels SET deleted_at = ",
                    ts_param!(4),
                    " WHERE id = $1 AND receiver_id = $2 AND item_id = $3 AND claimed_at IS NULL AND deleted_at IS NULL"
                )
            };
            let id = db_id(*parcel).ok_or_else(|| unstorable("mail_parcels.id"))?;
            let receiver = db_id(receiver.get()).ok_or_else(|| unstorable("mail_parcels.receiver_id"))?;
            let item = db_id(item.get()).ok_or_else(|| unstorable("mail_parcels.item_id"))?;
            let changed = sqlx::query(sql)
                .bind(id)
                .bind(receiver)
                .bind(item)
                .bind(ts(*at))
                .execute(&mut *connection)
                .await
                .map_err(database("settling a parcel"))?
                .rows_affected();
            // Claimed or deleted already (or never there): the item would be taken twice.
            if changed == 1 {
                Ok(())
            } else {
                Err(unstorable("mail_parcels.claimed_at"))
            }
        }
        RealmWrite::None
        | RealmWrite::Relations(_)
        | RealmWrite::Family(_)
        | RealmWrite::BazaarList(_)
        | RealmWrite::BazaarBuy { .. }
        | RealmWrite::BazaarClaim { .. }
        | RealmWrite::BazaarMod { .. } => Ok(()),
    }
}

/// Deletes the parcels `character` had not claimed (its deletion, inside its transaction) and logs their items received
/// and destroyed under the deletion's save version (`crate::mail::deleted_parcel_events`).
pub(super) async fn delete_parcels_of(
    connection: &mut PgConnection,
    character: i64,
    version: u64,
    at: crate::time::Timestamp,
) -> Result<(), RepoError> {
    const SQL: &str = concat!(
        "UPDATE mail_parcels SET deleted_at = ",
        ts_param!(2),
        " WHERE receiver_id = $1 AND claimed_at IS NULL AND deleted_at IS NULL ",
        "RETURNING id, item_snapshot::text AS item_snapshot"
    );
    let found = sqlx::query(SQL)
        .bind(character)
        .bind(ts(at))
        .fetch_all(&mut *connection)
        .await
        .map_err(database("deleting a deleted character's parcels"))?;
    let mut parcels = Vec::with_capacity(found.len());
    for row in &found {
        let snapshot: String = row.try_get("item_snapshot").map_err(database("reading a row"))?;
        parcels.push((
            rows::value::<i64, u64>(row, "id", "mail_parcels.id")?,
            crate::mail::ParcelItem::from_json(&snapshot)?,
        ));
    }
    // In the parcels' order, so the events' order is the same in every store.
    parcels.sort_by_key(|(id, _)| *id);
    let events = crate::mail::deleted_parcel_events(&parcels, version, at);
    super::items::log(connection, character, &events).await
}

/// The active parcels, for the realm audit (read in its snapshot).
pub(super) async fn escrow(connection: &mut PgConnection) -> Result<Vec<EscrowRow>, RepoError> {
    const SQL: &str = "SELECT id, item_id FROM mail_parcels WHERE claimed_at IS NULL AND deleted_at IS NULL \
                       ORDER BY item_id";
    sqlx::query(SQL)
        .fetch_all(&mut *connection)
        .await
        .map_err(database("reading the parcels"))?
        .iter()
        .map(|row| {
            Ok(EscrowRow {
                table: "mail_parcels",
                item: ItemInstanceId::new(rows::value::<i64, u64>(row, "item_id", "mail_parcels.item_id")?),
                reference: Some(rows::value::<i64, u64>(row, "id", "mail_parcels.id")?.to_string()),
            })
        })
        .collect()
}
