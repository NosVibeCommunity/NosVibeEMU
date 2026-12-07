//! The gold log (`gold_events`, migration 0006, D140) and the audit of a character against its stored rows (D142,
//! `docs/spec/economy/audit.md`).

use crate::error::RepoError;
use crate::item::{ItemEventKind, NewItemEvent, StoredItem};
use crate::time::Timestamp;
use ids::{CharacterId, ItemInstanceId};
use std::collections::BTreeMap;
use std::fmt::Write as _;

/// A gold event to store with a save. Its key (the version of the first snapshot that carried it, and its order among
/// that snapshot's gold events) makes a second store of it a no-op, as an item event's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NewGoldEvent {
    /// Its key: (save version, order).
    pub key: (u64, u32),
    /// When it happened.
    pub at: Timestamp,
    /// The change: never 0.
    pub delta: i64,
    /// The gold after it.
    pub balance: u64,
    /// What did it.
    pub source: String,
    /// More, as a JSON object's text.
    pub detail: Option<String>,
}

/// Checks that gold events fit their columns: the key and the balance fit, the delta is not 0, the detail is a JSON
/// object.
pub(crate) fn check_gold_events(events: &[NewGoldEvent]) -> Result<(), RepoError> {
    for event in events {
        if i64::try_from(event.key.0).is_err() {
            return Err(RepoError::Unstorable {
                column: "gold_events.save_version",
            });
        }
        if i64::try_from(event.balance).is_err() {
            return Err(RepoError::Unstorable {
                column: "gold_events.balance",
            });
        }
        if event.delta == 0 {
            return Err(RepoError::Unstorable {
                column: "gold_events.delta",
            });
        }
        if let Some(detail) = &event.detail {
            let object = serde_json::from_str::<serde_json::Value>(detail).is_ok_and(|value| value.is_object());
            if !object {
                return Err(RepoError::Unstorable {
                    column: "gold_events.detail",
                });
            }
        }
    }
    Ok(())
}

/// What an audit reads of a live character ([`crate::ItemRepository::audit`]): its stored gold and items, its gold
/// log and its item events, each log in key order (the order the world logged them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditData {
    /// The character.
    pub character: CharacterId,
    /// Its name.
    pub name: String,
    /// Its stored gold.
    pub gold: u64,
    /// Its stored items.
    pub items: Vec<StoredItem>,
    /// Its gold log, by key.
    pub gold_events: Vec<NewGoldEvent>,
    /// Its item events (tattoo changes included), by key.
    pub item_events: Vec<NewItemEvent>,
}

/// The first thing an audit found wrong (D142).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Mismatch {
    /// A gold event's balance is not the previous balance plus its delta (or the first one starts below 0).
    GoldChain {
        /// The event's key.
        key: (u64, u32),
        /// The balance the chain gives.
        expected: i128,
        /// The balance stored.
        balance: u64,
    },
    /// The last gold event's balance is not the stored gold.
    GoldStored {
        /// The last balance.
        balance: u64,
        /// The stored gold.
        gold: u64,
    },
    /// A stored item has no `created` event.
    NotCreated {
        /// The item.
        item: ItemInstanceId,
    },
    /// A stored item has a `destroyed` event.
    StoredButDestroyed {
        /// The item.
        item: ItemInstanceId,
        /// The event's key.
        key: (u64, u32),
    },
    /// An item was created and never destroyed, but is not stored.
    Lost {
        /// The item.
        item: ItemInstanceId,
    },
    /// A `changed` event names no values after it.
    ChangedWithoutValues {
        /// The item.
        item: ItemInstanceId,
        /// The event's key.
        key: (u64, u32),
    },
    /// A stored item's rarity or upgrade is not the value its last event that named it gave.
    Values {
        /// The item.
        item: ItemInstanceId,
        /// `rarity` or `upgrade`.
        value: &'static str,
        /// What the events give.
        logged: i64,
        /// What is stored.
        stored: i64,
    },
}

/// What an audit answers: the counts it checked and the first mismatch, if any.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AuditReport {
    /// The character.
    pub character: CharacterId,
    /// Its name.
    pub name: String,
    /// Its stored gold.
    pub gold: u64,
    /// How many gold events it checked.
    pub gold_events: usize,
    /// How many stored items it checked.
    pub items: usize,
    /// How many item events it checked.
    pub item_events: usize,
    /// The first mismatch; `None` when the character is clean.
    pub mismatch: Option<Mismatch>,
}

impl AuditReport {
    /// Whether nothing is wrong.
    #[must_use]
    pub const fn is_clean(&self) -> bool {
        self.mismatch.is_none()
    }

    /// The report as a JSON object's text (`audit.check`'s answer).
    #[must_use]
    pub fn to_json(&self) -> String {
        let mut out = String::new();
        let _ = write!(
            out,
            "{{\"character\":{},\"name\":{},\"clean\":{},\"gold\":{},\"gold_events\":{},\"items\":{},\
             \"item_events\":{},\"mismatch\":",
            self.character.get(),
            serde_json::Value::from(self.name.as_str()),
            self.is_clean(),
            self.gold,
            self.gold_events,
            self.items,
            self.item_events,
        );
        let key = |(version, seq): (u64, u32)| format!("[{version},{seq}]");
        let _ = match &self.mismatch {
            None => write!(out, "null"),
            Some(Mismatch::GoldChain {
                key: at,
                expected,
                balance,
            }) => write!(
                out,
                "{{\"kind\":\"gold_chain\",\"key\":{},\"expected\":{expected},\"balance\":{balance}}}",
                key(*at)
            ),
            Some(Mismatch::GoldStored { balance, gold }) => write!(
                out,
                "{{\"kind\":\"gold_stored\",\"balance\":{balance},\"gold\":{gold}}}"
            ),
            Some(Mismatch::NotCreated { item }) => {
                write!(out, "{{\"kind\":\"not_created\",\"item\":{}}}", item.get())
            }
            Some(Mismatch::StoredButDestroyed { item, key: at }) => write!(
                out,
                "{{\"kind\":\"stored_but_destroyed\",\"item\":{},\"key\":{}}}",
                item.get(),
                key(*at)
            ),
            Some(Mismatch::Lost { item }) => write!(out, "{{\"kind\":\"lost\",\"item\":{}}}", item.get()),
            Some(Mismatch::ChangedWithoutValues { item, key: at }) => write!(
                out,
                "{{\"kind\":\"changed_without_values\",\"item\":{},\"key\":{}}}",
                item.get(),
                key(*at)
            ),
            Some(Mismatch::Values {
                item,
                value,
                logged,
                stored,
            }) => write!(
                out,
                "{{\"kind\":\"values\",\"item\":{},\"value\":\"{value}\",\"logged\":{logged},\"stored\":{stored}}}",
                item.get()
            ),
        };
        out.push('}');
        out
    }
}

/// What the events say of one item, walked in order.
#[derive(Default)]
struct ItemTrail {
    created: bool,
    destroyed: Option<(u64, u32)>,
    rarity: Option<i64>,
    upgrade: Option<i64>,
}

/// Audits a character (D142): the gold log's balances chain (each the previous one plus its delta; the first one's
/// start, `balance - delta`, is the history before the log and must not be below 0), and the last one is the stored
/// gold; every stored item has a `created` event and no `destroyed` one; every item created and never destroyed is
/// stored; each `changed` event names values (a JSON object), and the last `rarity` and `upgrade` the events of a
/// stored item name are its stored ones. The first mismatch found, in that order.
#[must_use]
pub fn audit(data: &AuditData) -> AuditReport {
    let mut report = AuditReport {
        character: data.character,
        name: data.name.clone(),
        gold: data.gold,
        gold_events: data.gold_events.len(),
        items: data.items.len(),
        item_events: data.item_events.len(),
        mismatch: None,
    };
    report.mismatch = gold_mismatch(data).or_else(|| item_mismatch(data));
    report
}

fn gold_mismatch(data: &AuditData) -> Option<Mismatch> {
    let mut previous: Option<i128> = None;
    for event in &data.gold_events {
        let balance = i128::from(event.balance);
        let expected = match previous {
            Some(previous) => previous + i128::from(event.delta),
            // The history before the log: whatever it was, not below 0.
            None if balance - i128::from(event.delta) >= 0 => balance,
            None => balance - i128::from(event.delta),
        };
        if expected != balance {
            return Some(Mismatch::GoldChain {
                key: event.key,
                expected,
                balance: event.balance,
            });
        }
        previous = Some(balance);
    }
    match data.gold_events.last() {
        Some(last) if last.balance != data.gold => Some(Mismatch::GoldStored {
            balance: last.balance,
            gold: data.gold,
        }),
        _ => None,
    }
}

/// The value after an event of a detail's `name`: a number, or the last of `[before, after]` (D142's details).
fn value_after(values: &serde_json::Value, name: &str) -> Option<i64> {
    match values.get(name)? {
        serde_json::Value::Array(pair) => pair.last()?.as_i64(),
        value => value.as_i64(),
    }
}

fn item_mismatch(data: &AuditData) -> Option<Mismatch> {
    let mut trails: BTreeMap<ItemInstanceId, ItemTrail> = BTreeMap::new();
    for event in &data.item_events {
        let Some(item) = event.item else {
            continue; // A tattoo change.
        };
        let trail = trails.entry(item).or_default();
        match event.kind {
            ItemEventKind::Created => trail.created = true,
            ItemEventKind::Destroyed => trail.destroyed = Some(event.key),
            ItemEventKind::Changed | ItemEventKind::Tattoo => {}
        }
        let values = event
            .detail
            .as_deref()
            .and_then(|detail| serde_json::from_str::<serde_json::Value>(detail).ok())
            .filter(serde_json::Value::is_object);
        match (&values, event.kind) {
            (None, ItemEventKind::Changed) => {
                return Some(Mismatch::ChangedWithoutValues { item, key: event.key });
            }
            (Some(values), ItemEventKind::Created | ItemEventKind::Changed) => {
                if let Some(rarity) = value_after(values, "rarity") {
                    trail.rarity = Some(rarity);
                }
                if let Some(upgrade) = value_after(values, "upgrade") {
                    trail.upgrade = Some(upgrade);
                }
            }
            _ => {}
        }
    }
    for item in &data.items {
        let Some(trail) = trails.get(&item.id).filter(|trail| trail.created) else {
            return Some(Mismatch::NotCreated { item: item.id });
        };
        if let Some(key) = trail.destroyed {
            return Some(Mismatch::StoredButDestroyed { item: item.id, key });
        }
        let stored = [
            ("rarity", trail.rarity, i64::from(item.values.rarity.get())),
            ("upgrade", trail.upgrade, i64::from(item.values.upgrade)),
        ];
        for (value, logged, stored) in stored {
            if let Some(logged) = logged.filter(|&logged| logged != stored) {
                return Some(Mismatch::Values {
                    item: item.id,
                    value,
                    logged,
                    stored,
                });
            }
        }
    }
    let stored: std::collections::BTreeSet<ItemInstanceId> = data.items.iter().map(|item| item.id).collect();
    trails
        .iter()
        .find(|(item, trail)| trail.created && trail.destroyed.is_none() && !stored.contains(item))
        .map(|(&item, _)| Mismatch::Lost { item })
}
