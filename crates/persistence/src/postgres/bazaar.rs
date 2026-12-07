//! NosBazaar's rows on PostgreSQL (migration 0010, D167): each change inside the acting character's save transaction
//! ([`super::realm::apply`]), the realm's load at start, and the realm audit's read of the listings.

use super::rows::{self, Violation, database, db_id, ts_column, ts_param};
use crate::bazaar::{ListingAudit, ListingRow, LoadedListing};
use crate::error::RepoError;
use crate::realm::EscrowRow;
use ids::{CharacterId, ItemInstanceId};
use sqlx::Row;
use sqlx::postgres::{PgConnection, PgPool};

/// The table a stale or missing listing is reported against: the realm decided the change on the version it holds,
/// so another one here is a fault (the write is refused, the save parked, the reservation kept).
const VERSION: RepoError = RepoError::Unstorable {
    column: "bazaar_listings.version",
};

fn id(value: u64, column: &'static str) -> Result<i64, RepoError> {
    db_id(value).ok_or(RepoError::Unstorable { column })
}

/// Inserts a listing.
pub(super) async fn insert(connection: &mut PgConnection, row: &ListingRow) -> Result<(), RepoError> {
    const SQL: &str = concat!(
        "INSERT INTO bazaar_listings (id, seller_id, item_id, item_snapshot, amount, sold_amount, price_per_item, ",
        "is_package, used_medal, duration_days, listed_at, expires_at, gold_held, sale_fee_percent, version) ",
        "VALUES ($1, $2, $3, $4::jsonb, $5, $6, $7, $8, $9, $10, ",
        ts_param!(11),
        ", ",
        ts_param!(12),
        ", $13, $14, $15)"
    );
    row.check_storable()?;
    let unknown = || RepoError::Unstorable {
        column: "bazaar_listings.seller_id",
    };
    sqlx::query(SQL)
        .bind(id(row.id, "bazaar_listings.id")?)
        .bind(db_id(row.seller.get()).ok_or_else(unknown)?)
        .bind(id(row.item_id.get(), "bazaar_listings.item_id")?)
        .bind(row.snapshot_json())
        .bind(i16::try_from(row.amount).unwrap_or(i16::MAX))
        .bind(i16::try_from(row.sold).unwrap_or(i16::MAX))
        .bind(id(row.price, "bazaar_listings.price_per_item")?)
        .bind(row.package)
        .bind(row.medal)
        .bind(i16::try_from(row.days).unwrap_or(i16::MAX))
        .bind(rows::ts(row.listed_at))
        .bind(rows::ts(row.expires_at))
        .bind(id(row.gold_held, "bazaar_listings.gold_held")?)
        .bind(i16::from(row.sale_fee_percent))
        .bind(id(row.version, "bazaar_listings.version")?)
        .execute(&mut *connection)
        .await
        .map_err(|e| match rows::violation(&e) {
            Some(Violation::ForeignKey) => unknown(),
            Some(Violation::Unique(_)) => RepoError::Unstorable {
                column: "bazaar_listings.item_id",
            },
            None => database("inserting a listing")(e),
        })?;
    Ok(())
}

/// A sale: `amount` more sold and `gold` more held, at `version` with `amount` left.
pub(super) async fn buy(
    connection: &mut PgConnection,
    listing: u64,
    version: u64,
    amount: u16,
    gold: u64,
) -> Result<(), RepoError> {
    const SQL: &str = "UPDATE bazaar_listings SET sold_amount = sold_amount + $3, gold_held = gold_held + $4, \
                       version = version + 1 WHERE id = $1 AND version = $2 AND sold_amount + $3 <= amount";
    let done = sqlx::query(SQL)
        .bind(id(listing, "bazaar_listings.id")?)
        .bind(id(version, "bazaar_listings.version")?)
        .bind(i16::try_from(amount).unwrap_or(i16::MAX))
        .bind(id(gold, "bazaar_listings.gold_held")?)
        .execute(&mut *connection)
        .await
        .map_err(database("selling from a listing"))?;
    if done.rows_affected() == 1 {
        Ok(())
    } else {
        Err(VERSION)
    }
}

/// A claim: the listing deleted, if it is `seller`'s at `version`.
pub(super) async fn claim(
    connection: &mut PgConnection,
    listing: u64,
    seller: CharacterId,
    version: u64,
) -> Result<(), RepoError> {
    const SQL: &str = "DELETE FROM bazaar_listings WHERE id = $1 AND seller_id = $2 AND version = $3";
    let done = sqlx::query(SQL)
        .bind(id(listing, "bazaar_listings.id")?)
        .bind(id(seller.get(), "bazaar_listings.seller_id")?)
        .bind(id(version, "bazaar_listings.version")?)
        .execute(&mut *connection)
        .await
        .map_err(database("claiming a listing"))?;
    if done.rows_affected() == 1 {
        Ok(())
    } else {
        Err(VERSION)
    }
}

/// A price change, if the listing is `seller`'s at `version` and nothing of it sold.
pub(super) async fn modify(
    connection: &mut PgConnection,
    listing: u64,
    seller: CharacterId,
    version: u64,
    price: u64,
) -> Result<(), RepoError> {
    const SQL: &str = "UPDATE bazaar_listings SET price_per_item = $4, version = version + 1 \
                       WHERE id = $1 AND seller_id = $2 AND sold_amount = 0 AND version = $3";
    let done = sqlx::query(SQL)
        .bind(id(listing, "bazaar_listings.id")?)
        .bind(id(seller.get(), "bazaar_listings.seller_id")?)
        .bind(id(version, "bazaar_listings.version")?)
        .bind(id(price, "bazaar_listings.price_per_item")?)
        .execute(&mut *connection)
        .await
        .map_err(database("changing a listing's price"))?;
    if done.rows_affected() == 1 {
        Ok(())
    } else {
        Err(VERSION)
    }
}

/// Every listing with its seller's name now, by number.
const LOAD: &str = concat!(
    "SELECT l.id, l.seller_id, l.item_id, l.item_snapshot::text AS item_snapshot, l.amount, l.sold_amount, ",
    "l.price_per_item, l.is_package, l.used_medal, l.duration_days, ",
    ts_column!("l.listed_at"),
    " AS listed_at, ",
    ts_column!("l.expires_at"),
    " AS expires_at, l.gold_held, l.sale_fee_percent, l.version, c.name AS seller_name ",
    "FROM bazaar_listings l JOIN characters c ON c.id = l.seller_id ORDER BY l.id"
);

fn listing(row: &sqlx::postgres::PgRow) -> Result<ListingRow, RepoError> {
    let snapshot: String = row.try_get("item_snapshot").map_err(database("reading a row"))?;
    let item = ListingRow::values_of(&snapshot)?;
    let listing = ListingRow {
        id: rows::value::<i64, u64>(row, "id", "bazaar_listings.id")?,
        seller: CharacterId::new(rows::value::<i64, u64>(row, "seller_id", "bazaar_listings.seller_id")?),
        item_id: ItemInstanceId::new(rows::value::<i64, u64>(row, "item_id", "bazaar_listings.item_id")?),
        amount: rows::value::<i16, u16>(row, "amount", "bazaar_listings.amount")?,
        sold: rows::value::<i16, u16>(row, "sold_amount", "bazaar_listings.sold_amount")?,
        price: rows::value::<i64, u64>(row, "price_per_item", "bazaar_listings.price_per_item")?,
        package: row.try_get("is_package").map_err(database("reading a row"))?,
        medal: row.try_get("used_medal").map_err(database("reading a row"))?,
        days: rows::value::<i16, u16>(row, "duration_days", "bazaar_listings.duration_days")?,
        listed_at: rows::timestamp(row, "listed_at")?,
        expires_at: rows::timestamp(row, "expires_at")?,
        gold_held: rows::value::<i64, u64>(row, "gold_held", "bazaar_listings.gold_held")?,
        sale_fee_percent: rows::value::<i16, u8>(row, "sale_fee_percent", "bazaar_listings.sale_fee_percent")?,
        version: rows::value::<i64, u64>(row, "version", "bazaar_listings.version")?,
        item,
    };
    if listing.item.amount != listing.amount {
        return Err(RepoError::Corrupt {
            column: "bazaar_listings.item_snapshot",
        });
    }
    Ok(listing)
}

/// Every listing with its seller's name now, by number.
pub(super) async fn load(pool: &PgPool) -> Result<Vec<LoadedListing>, RepoError> {
    let found = sqlx::query(LOAD)
        .fetch_all(pool)
        .await
        .map_err(database("reading the bazaar listings"))?;
    found
        .iter()
        .map(|row| {
            Ok(LoadedListing {
                row: listing(row)?,
                seller_name: row.try_get("seller_name").map_err(database("reading a row"))?,
            })
        })
        .collect()
}

/// The listings as the realm audit reads them: each an escrow row of its item, and its gold.
pub(super) async fn audit(connection: &mut PgConnection) -> Result<(Vec<EscrowRow>, Vec<ListingAudit>), RepoError> {
    const SQL: &str = "SELECT id, item_id, price_per_item, sold_amount, gold_held FROM bazaar_listings ORDER BY id";
    let found = sqlx::query(SQL)
        .fetch_all(&mut *connection)
        .await
        .map_err(database("reading the bazaar listings"))?;
    let mut escrow = Vec::with_capacity(found.len());
    let mut listings = Vec::with_capacity(found.len());
    for row in &found {
        let listing = ListingAudit {
            id: rows::value::<i64, u64>(row, "id", "bazaar_listings.id")?,
            item: ItemInstanceId::new(rows::value::<i64, u64>(row, "item_id", "bazaar_listings.item_id")?),
            price: rows::value::<i64, u64>(row, "price_per_item", "bazaar_listings.price_per_item")?,
            sold: rows::value::<i16, u16>(row, "sold_amount", "bazaar_listings.sold_amount")?,
            gold_held: rows::value::<i64, u64>(row, "gold_held", "bazaar_listings.gold_held")?,
        };
        escrow.push(EscrowRow {
            table: "bazaar_listings",
            item: listing.item,
            reference: Some(listing.id.to_string()),
        });
        listings.push(listing);
    }
    Ok((escrow, listings))
}
