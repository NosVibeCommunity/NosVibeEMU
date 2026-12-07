//! NosBazaar's rows (migration 0010, D167; `docs/spec/bazaar/bazaar.md` §6): a listing holds its item, with its
//! number and values (`item_snapshot`), and the gold its buyers paid until its seller claims it. Every change is a
//! [`crate::RealmWrite`] written with the acting character's save.

use crate::error::RepoError;
use crate::item::{ItemLines, ItemValues};
use crate::time::Timestamp;
use ids::{CharacterId, ItemInstanceId, ItemVnum, Rarity};
use serde::{Deserialize, Serialize};

/// A listing's row (`bazaar_listings`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListingRow {
    /// Its number (the seller's shard gives it from the item numbers: never twice).
    pub id: u64,
    /// The seller.
    pub seller: CharacterId,
    /// The item's number, as it was in the seller's inventory.
    pub item_id: ItemInstanceId,
    /// The item's values, its amount the listing's.
    pub item: ItemValues,
    /// How many were listed.
    pub amount: u16,
    /// How many were sold.
    pub sold: u16,
    /// The price of one.
    pub price: u64,
    /// Whether it sells only whole.
    pub package: bool,
    /// Whether it was listed with a NosMerchant Medal.
    pub medal: bool,
    /// For how many days.
    pub days: u16,
    /// When it was listed.
    pub listed_at: Timestamp,
    /// When its sale ends.
    pub expires_at: Timestamp,
    /// The gold its buyers paid, held for the seller: `price × sold`.
    pub gold_held: u64,
    /// The sale fee taken at claim, in percent of the gold held.
    pub sale_fee_percent: u8,
    /// Its version (the next change names it).
    pub version: u64,
}

/// A listing as the realm loads it at start: its row and its seller's name as it is now (read with the row).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedListing {
    /// The row.
    pub row: ListingRow,
    /// The seller's name.
    pub seller_name: String,
}

impl ListingRow {
    /// Checks that the row fits its columns and checks: an amount above 0 and within `smallint`, the sold part
    /// within it, a price above 0, days above 0, the sale fee at most 100 %, every number within its signed column,
    /// and the item's amount the listing's.
    ///
    /// # Errors
    /// [`RepoError::Unstorable`] naming the column.
    pub fn check_storable(&self) -> Result<(), RepoError> {
        let fail = |column| Err(RepoError::Unstorable { column });
        if self.amount == 0 || i16::try_from(self.amount).is_err() || self.item.amount != self.amount {
            return fail("bazaar_listings.amount");
        }
        if self.sold > self.amount {
            return fail("bazaar_listings.sold_amount");
        }
        if self.price == 0 || i64::try_from(self.price).is_err() {
            return fail("bazaar_listings.price_per_item");
        }
        if self.days == 0 || i16::try_from(self.days).is_err() {
            return fail("bazaar_listings.duration_days");
        }
        if self.sale_fee_percent > 100 {
            return fail("bazaar_listings.sale_fee_percent");
        }
        if i64::try_from(self.gold_held).is_err() {
            return fail("bazaar_listings.gold_held");
        }
        if i64::try_from(self.id).is_err() || self.id == 0 {
            return fail("bazaar_listings.id");
        }
        if i64::try_from(self.item_id.get()).is_err() || self.item_id.get() == 0 {
            return fail("bazaar_listings.item_id");
        }
        if i64::try_from(self.version).is_err() {
            return fail("bazaar_listings.version");
        }
        Ok(())
    }

    /// The `item_snapshot` column's JSON text.
    #[must_use]
    pub fn snapshot_json(&self) -> String {
        serde_json::to_string(&SnapshotDoc::of(&self.item)).unwrap_or_else(|_| "{}".to_owned())
    }

    /// The item's values of an `item_snapshot` column's JSON text.
    ///
    /// # Errors
    /// [`RepoError::Corrupt`] when it does not read, or is of a newer lines version.
    pub fn values_of(json: &str) -> Result<ItemValues, RepoError> {
        let corrupt = || RepoError::Corrupt {
            column: "bazaar_listings.item_snapshot",
        };
        let doc: SnapshotDoc = serde_json::from_str(json).map_err(|_| corrupt())?;
        if !ItemLines::reads(doc.lines_version) {
            return Err(corrupt());
        }
        Ok(ItemValues {
            vnum: ItemVnum::new(doc.vnum),
            amount: doc.amount,
            rarity: Rarity::new(doc.rarity).ok_or_else(corrupt)?,
            upgrade: doc.upgrade,
            bound_to: doc.bound_to.map(CharacterId::new),
            expires_at: doc.expires_at.map(Timestamp::from_unix_micros),
            lines: doc.lines,
        })
    }
}

/// The `item_snapshot` document: an item's values with the lines version they are written in (the `items` table's
/// columns and its `lines`, `ItemLines::VERSION`).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct SnapshotDoc {
    vnum: u32,
    amount: u16,
    rarity: i8,
    upgrade: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bound_to: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires_at: Option<i64>,
    lines_version: i16,
    #[serde(default)]
    lines: ItemLines,
}

impl SnapshotDoc {
    fn of(values: &ItemValues) -> Self {
        Self {
            vnum: values.vnum.get(),
            amount: values.amount,
            rarity: values.rarity.get(),
            upgrade: values.upgrade,
            bound_to: values.bound_to.map(CharacterId::get),
            expires_at: values.expires_at.map(Timestamp::unix_micros),
            lines_version: ItemLines::VERSION,
            lines: values.lines.clone(),
        }
    }
}

/// A listing as the realm audit reads it (D155, D167): its item and the gold it holds against what was sold.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListingAudit {
    /// The listing.
    pub id: u64,
    /// Its item.
    pub item: ItemInstanceId,
    /// The price of one.
    pub price: u64,
    /// How many were sold.
    pub sold: u16,
    /// The gold held.
    pub gold_held: u64,
}
