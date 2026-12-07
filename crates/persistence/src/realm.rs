//! The realm's rows (D156, migration 0007): what a realm write changes, stored with a character's save
//! (`CharacterRepository::save_character_with`) or alone (`RealmRepository::apply_realm`), and the realm audit of the
//! item transfers (D155, `docs/spec/economy/audit.md` §4).

use crate::error::RepoError;
use crate::family::FamilyWriteRow;
use crate::mail::StoredParcel;
use crate::time::Timestamp;
use ids::{CharacterId, ItemInstanceId};
use std::collections::{BTreeMap, BTreeSet};
use std::fmt::Write as _;

/// One direction of a relation, set or cleared (`character_relations`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct RelationRow {
    /// Whose relation.
    pub character: CharacterId,
    /// To whom.
    pub related: CharacterId,
    /// The relation's code after the change (`-1` blacklisted, `1` friend, `2` hidden spouse, `5` spouse); `None`
    /// deletes the row.
    pub relation: Option<i16>,
}

/// A relation as the realm loads it: the related character, the relation's code, and the related character's name now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamedRelation {
    /// The related character.
    pub related: CharacterId,
    /// The relation's code (`-1` blacklisted, `1` friend, `2` hidden spouse, `5` spouse).
    pub relation: i16,
    /// Its name.
    pub name: String,
}

/// The realm rows one write changes, in one transaction (the game's `realm::RealmWrite`, converted by the host).
///
/// *Extension point:* the family and bazaar tables add their variants, each with the version its optimistic check
/// expects.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum RealmWrite {
    /// No row (the operation's realm side is in the realm's memory only).
    #[default]
    None,
    /// Relations set or cleared.
    Relations(Vec<RelationRow>),
    /// A parcel made (`mail_parcels`, migration 0009): its item in escrow. Refused as unstorable when a parcel of the
    /// number or an active one of the item exists, or the receiver does not.
    MailParcelCreate(Box<StoredParcel>),
    /// A parcel claimed by its receiver: marked claimed at `at`, only while it is neither claimed nor deleted (else the
    /// whole write is refused as unstorable: the item would be taken twice).
    MailParcelClaim {
        /// The parcel.
        parcel: u64,
        /// Its receiver.
        receiver: CharacterId,
        /// Its item.
        item: ItemInstanceId,
        /// When.
        at: Timestamp,
    },
    /// A parcel deleted by its receiver: marked deleted at `at`, under the same rule as a claim.
    MailParcelDelete {
        /// The parcel.
        parcel: u64,
        /// Its receiver.
        receiver: CharacterId,
        /// Its item.
        item: ItemInstanceId,
        /// When.
        at: Timestamp,
    },
    /// Family rows (migration 0008): with a save (founding, an upgrade, the warehouse, each checking the family's
    /// version) or alone (the write-behind).
    Family(FamilyWriteRow),
}

impl RealmWrite {
    /// Checks that the rows fit their columns: a relation of a character to itself is refused (the table's check).
    ///
    /// # Errors
    /// [`RepoError::Unstorable`].
    pub fn check_storable(&self) -> Result<(), RepoError> {
        let fits = |id: u64| id > 0 && i64::try_from(id).is_ok();
        match self {
            Self::None => Ok(()),
            Self::MailParcelCreate(parcel) => {
                if !fits(parcel.id) || !fits(parcel.receiver.get()) {
                    return Err(RepoError::Unstorable {
                        column: "mail_parcels.id",
                    });
                }
                let name = parcel.sender_name.chars().count();
                if name == 0 || name > 255 {
                    return Err(RepoError::Unstorable {
                        column: "mail_parcels.sender_name",
                    });
                }
                parcel.item.to_json().map(|_| ())
            }
            Self::MailParcelClaim {
                parcel, receiver, item, ..
            }
            | Self::MailParcelDelete {
                parcel, receiver, item, ..
            } => {
                if fits(*parcel) && fits(receiver.get()) && fits(item.get()) {
                    Ok(())
                } else {
                    Err(RepoError::Unstorable {
                        column: "mail_parcels.id",
                    })
                }
            }
            Self::Family(write) => write.check_storable(),
            Self::Relations(rows) => {
                if rows.iter().any(|row| row.character == row.related) {
                    return Err(RepoError::Unstorable {
                        column: "character_relations.related_character_id",
                    });
                }
                Ok(())
            }
        }
    }
}

/// A `sent` or `received` item event, as the realm audit reads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TransferEvent {
    /// The character whose event it is.
    pub character: CharacterId,
    /// The item.
    pub item: ItemInstanceId,
    /// `true` for `received`, `false` for `sent`.
    pub received: bool,
    /// The event's key.
    pub key: (u64, u32),
    /// Its detail's `ref` (a number or a text, as JSON text), if any.
    pub reference: Option<String>,
}

impl TransferEvent {
    /// The `ref` of an event's detail (a JSON object's text), as JSON text.
    #[must_use]
    pub fn reference_of(detail: Option<&str>) -> Option<String> {
        let value = serde_json::from_str::<serde_json::Value>(detail?).ok()?;
        value.get("ref").map(serde_json::Value::to_string)
    }
}

/// An item held in escrow (a bazaar listing, a mail parcel, the family warehouse; tasks 8.5, 8.6, 8.8): its table and
/// the `ref` its `sent` event names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EscrowRow {
    /// The table.
    pub table: &'static str,
    /// The item.
    pub item: ItemInstanceId,
    /// The reference of the transfer that put it there (the listing's, parcel's or warehouse slot's number).
    pub reference: Option<String>,
}

/// What the realm audit reads ([`crate::ItemRepository::audit_realm`]): every transfer event, where each transferred
/// item is stored, and every escrow row. Read in one snapshot of the store.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RealmAuditData {
    /// Every `sent` and `received` event, by item then key.
    pub transfers: Vec<TransferEvent>,
    /// The owner of each transferred item that is stored in `items`.
    pub stored: Vec<(ItemInstanceId, CharacterId)>,
    /// Every escrow row: the active parcels (`mail_parcels`, task 8.6) and the family warehouse
    /// (`family_warehouse_items`, task 8.5); the bazaar adds its own.
    pub escrow: Vec<EscrowRow>,
}

/// The first thing the realm audit found wrong.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RealmMismatch {
    /// A `sent` has neither its `received` (same item, same `ref`) nor an escrow row holding the item: lost in transit.
    Unpaired {
        /// The item.
        item: ItemInstanceId,
        /// The `ref`.
        reference: Option<String>,
    },
    /// A `received` has no `sent` (same item, same `ref`): an item out of nowhere.
    ReceivedWithoutSent {
        /// The item.
        item: ItemInstanceId,
        /// The `ref`.
        reference: Option<String>,
    },
    /// One `sent` was received twice: a duplicate.
    DuplicateReceived {
        /// The item.
        item: ItemInstanceId,
        /// The `ref`.
        reference: Option<String>,
    },
    /// An item is stored with a character and held in escrow at once: a duplicate.
    StoredAndEscrowed {
        /// The item.
        item: ItemInstanceId,
        /// The escrow's table.
        table: &'static str,
    },
}

/// What the realm audit answers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RealmAuditReport {
    /// How many `sent` events it checked.
    pub sent: usize,
    /// How many `received` events.
    pub received: usize,
    /// How many escrow rows.
    pub escrowed: usize,
    /// The first mismatch; `None` when clean.
    pub mismatch: Option<RealmMismatch>,
}

impl RealmAuditReport {
    /// Whether nothing is wrong.
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.mismatch.is_none()
    }

    /// The report as a JSON object's text (`audit.realm`'s answer).
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        let _ = write!(
            out,
            "{{\"clean\":{},\"sent\":{},\"received\":{},\"escrowed\":{},\"mismatch\":",
            self.is_clean(),
            self.sent,
            self.received,
            self.escrowed
        );
        let reference = |reference: &Option<String>| reference.clone().unwrap_or_else(|| "null".to_owned());
        let _ = match &self.mismatch {
            None => write!(out, "null"),
            Some(RealmMismatch::Unpaired { item, reference: r }) => write!(
                out,
                "{{\"kind\":\"unpaired\",\"item\":{},\"ref\":{}}}",
                item.get(),
                reference(r)
            ),
            Some(RealmMismatch::ReceivedWithoutSent { item, reference: r }) => write!(
                out,
                "{{\"kind\":\"received_without_sent\",\"item\":{},\"ref\":{}}}",
                item.get(),
                reference(r)
            ),
            Some(RealmMismatch::DuplicateReceived { item, reference: r }) => write!(
                out,
                "{{\"kind\":\"duplicate_received\",\"item\":{},\"ref\":{}}}",
                item.get(),
                reference(r)
            ),
            Some(RealmMismatch::StoredAndEscrowed { item, table }) => write!(
                out,
                "{{\"kind\":\"stored_and_escrowed\",\"item\":{},\"table\":\"{table}\"}}",
                item.get()
            ),
        };
        out.push('}');
        out
    }
}

/// The realm audit (D155): every `sent` pairs with exactly one `received` of the same item and `ref`, or with an escrow
/// row holding the item; every `received` has its `sent`; no item is stored with a character and in escrow at once.
/// The first mismatch, in item order.
#[must_use]
pub fn audit_realm(data: &RealmAuditData) -> RealmAuditReport {
    type Key = (ItemInstanceId, Option<String>);
    let mut sent: BTreeMap<Key, usize> = BTreeMap::new();
    let mut received: BTreeMap<Key, usize> = BTreeMap::new();
    for event in &data.transfers {
        let key = (event.item, event.reference.clone());
        *if event.received { &mut received } else { &mut sent }
            .entry(key)
            .or_default() += 1;
    }
    let escrowed: BTreeSet<ItemInstanceId> = data.escrow.iter().map(|row| row.item).collect();
    let mut report = RealmAuditReport {
        sent: sent.values().sum(),
        received: received.values().sum(),
        escrowed: data.escrow.len(),
        mismatch: None,
    };
    let stored: BTreeSet<ItemInstanceId> = data.stored.iter().map(|&(item, _)| item).collect();
    report.mismatch = data
        .escrow
        .iter()
        .find(|row| stored.contains(&row.item))
        .map(|row| RealmMismatch::StoredAndEscrowed {
            item: row.item,
            table: row.table,
        })
        .or_else(|| {
            sent.iter().find_map(|((item, reference), _)| {
                let key = (*item, reference.clone());
                match received.get(&key).copied().unwrap_or(0) {
                    1 => None,
                    0 if escrowed.contains(item) => None,
                    0 => Some(RealmMismatch::Unpaired {
                        item: *item,
                        reference: reference.clone(),
                    }),
                    _ => Some(RealmMismatch::DuplicateReceived {
                        item: *item,
                        reference: reference.clone(),
                    }),
                }
            })
        })
        .or_else(|| {
            received
                .keys()
                .find(|key| !sent.contains_key(*key))
                .map(|(item, reference)| RealmMismatch::ReceivedWithoutSent {
                    item: *item,
                    reference: reference.clone(),
                })
        });
    report
}
