//! The families' rows (migration 0008, D163, D164; `docs/spec/families/families.md`): what a family write changes
//! ([`FamilyWriteRow`], part of a [`crate::RealmWrite`]) and what the realm loads at its start ([`LoadedFamilyRows`]).
//! The game's types are `realm::family_msg`'s; the host converts between them.

use crate::error::RepoError;
use crate::item::{ItemLines, ItemValues, StoredItem};
use crate::realm::EscrowRow;
use crate::time::Timestamp;
use ids::{CharacterId, FamilyId, ItemInstanceId, ItemVnum, Rarity};
use serde::{Deserialize, Serialize};

/// What keepers and members may do (`fauth`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StoredFamilyRights {
    /// Keepers may invite.
    pub keeper_invite: bool,
    /// Keepers may set the notice.
    pub keeper_notice: bool,
    /// Keepers may shout.
    pub keeper_shout: bool,
    /// Keepers may read the warehouse history.
    pub keeper_history: bool,
    /// Keepers' warehouse right (0 none, 1 put, 2 put and withdraw).
    pub keeper_warehouse: i16,
    /// Members may read the warehouse history.
    pub member_history: bool,
    /// Members' warehouse right.
    pub member_warehouse: i16,
}

/// A member's row (`family_members`), with its character's name, level, hero level, class and gender as they are now
/// (read with the row, never copied: only the loads fill them; a write ignores them).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFamilyMember {
    /// The character.
    pub character: CharacterId,
    /// Its rank (0 head, 1 deputy, 2 keeper, 3 member).
    pub authority: i16,
    /// Its title (0 to 23).
    pub title: i16,
    /// Its quote of the day.
    pub daily_message: String,
    /// The UTC day of its last quote.
    pub daily_message_day: i32,
    /// The family experience it brought.
    pub experience: u64,
    /// When it joined.
    pub joined_at: Timestamp,
    /// When it was last online.
    pub last_online_at: Timestamp,
    /// Its name (read).
    pub name: String,
    /// Its level (read).
    pub level: u8,
    /// Its hero level (read).
    pub hero_level: u8,
    /// Its class's code (read).
    pub class: u8,
    /// Its gender's code (read).
    pub gender: u8,
}

/// A family's rows (`families`, `family_upgrades`, `family_members`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFamily {
    /// Its number (the realm's).
    pub id: FamilyId,
    /// Its name.
    pub name: String,
    /// Its level.
    pub level: i16,
    /// Its experience.
    pub experience: u64,
    /// Its faction.
    pub faction: i16,
    /// The head's shown gender.
    pub head_gender: i16,
    /// Its notice.
    pub notice: String,
    /// The rights.
    pub rights: StoredFamilyRights,
    /// The version of its economic rows.
    pub version: u64,
    /// Its upgrades, by item.
    pub upgrades: Vec<u32>,
    /// Its members.
    pub members: Vec<StoredFamilyMember>,
}

/// An item in the family warehouse: its slot, the whole item (its number kept), whether it stacks, and the `ref` of
/// the `sent` event that put it there (0: none, an item split inside the warehouse).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredStashItem {
    /// The slot.
    pub slot: u16,
    /// The item (its place is not stored: the slot is).
    pub item: StoredItem,
    /// Whether two stacks of it merge.
    pub stacks: bool,
    /// The transfer that put it there.
    pub reference: u64,
}

/// A family history entry (`family_logs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredFamilyLog {
    /// Its kind (`FamilyLogType`).
    pub kind: i16,
    /// Who.
    pub actor: String,
    /// Its values.
    pub args: [String; 3],
    /// When.
    pub at: Timestamp,
}

/// A warehouse history entry (`family_warehouse_logs`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredStashLog {
    /// Withdrawn (else put).
    pub withdraw: bool,
    /// Who.
    pub actor: String,
    /// The item.
    pub vnum: u32,
    /// How many.
    pub amount: u32,
    /// When.
    pub at: Timestamp,
}

/// The family rows one write changes (see [`crate::RealmWrite::Family`]).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FamilyWriteRow {
    /// A new family with its members (written with the founder's save).
    Create(StoredFamily),
    /// An upgrade bought (with the head's save): the family's version checked and raised.
    Upgrade {
        /// The family.
        family: FamilyId,
        /// The version expected.
        version: u64,
        /// The upgrade.
        vnum: u32,
    },
    /// Warehouse slots set (with the acting member's save): the version checked and raised; a history entry, the
    /// oldest beyond `max_logs` deleted.
    Stash {
        /// The family.
        family: FamilyId,
        /// The version expected.
        version: u64,
        /// The slots after it: each slot's item, or none (emptied).
        slots: Vec<(u16, Option<StoredStashItem>)>,
        /// The history entry.
        log: Option<StoredStashLog>,
        /// The entries kept.
        max_logs: u16,
    },
    /// The family's own row (write-behind).
    Family {
        /// The family.
        family: FamilyId,
        /// Its level.
        level: i16,
        /// Its experience.
        experience: u64,
        /// Its faction.
        faction: i16,
        /// The head's shown gender.
        head_gender: i16,
        /// Its notice.
        notice: String,
        /// The rights.
        rights: StoredFamilyRights,
    },
    /// A member's row set, or deleted (write-behind).
    Member {
        /// The family.
        family: FamilyId,
        /// The character.
        character: CharacterId,
        /// Its row; none deletes it.
        member: Option<StoredFamilyMember>,
    },
    /// Several members' rows set in one transaction, in order (a head handing the family over, two ranks swapped:
    /// the member who stops being the head first, so the store never holds two heads nor none; write-behind).
    Members {
        /// The family.
        family: FamilyId,
        /// Their rows, in order.
        members: Vec<StoredFamilyMember>,
    },
    /// A history entry (write-behind).
    Log {
        /// The family.
        family: FamilyId,
        /// The entry.
        log: StoredFamilyLog,
        /// The entries kept.
        max_logs: u16,
    },
    /// The family disbanded (write-behind): its members' rows deleted, the family marked.
    Disband {
        /// The family.
        family: FamilyId,
        /// When.
        at: Timestamp,
    },
}

impl FamilyWriteRow {
    /// Checks that its values fit their columns.
    ///
    /// # Errors
    /// [`RepoError::Unstorable`].
    pub fn check_storable(&self) -> Result<(), RepoError> {
        let fits_u64 = |value: u64, column| {
            i64::try_from(value)
                .map(|_| ())
                .map_err(|_| RepoError::Unstorable { column })
        };
        match self {
            Self::Create(family) => {
                fits_u64(family.id.get(), "families.id")?;
                fits_u64(family.experience, "families.experience")?;
                fits_u64(family.version, "families.version")?;
                if family.id.get() == 0 {
                    return Err(RepoError::Unstorable { column: "families.id" });
                }
                for member in &family.members {
                    fits_u64(member.experience, "family_members.experience")?;
                }
                Ok(())
            }
            Self::Upgrade { family, version, .. } => {
                fits_u64(family.get(), "families.id")?;
                fits_u64(*version, "families.version")
            }
            Self::Stash {
                family, version, slots, ..
            } => {
                fits_u64(family.get(), "families.id")?;
                fits_u64(*version, "families.version")?;
                for (slot, item) in slots {
                    if i16::try_from(*slot).is_err() {
                        return Err(RepoError::Unstorable {
                            column: "family_warehouse_items.slot",
                        });
                    }
                    if let Some(item) = item {
                        fits_u64(item.item.id.get(), "family_warehouse_items.item_id")?;
                    }
                }
                Ok(())
            }
            Self::Family { experience, .. } => fits_u64(*experience, "families.experience"),
            Self::Member { member, .. } => member
                .as_ref()
                .map_or(Ok(()), |m| fits_u64(m.experience, "family_members.experience")),
            Self::Members { members, .. } => members
                .iter()
                .try_for_each(|m| fits_u64(m.experience, "family_members.experience")),
            Self::Log { .. } | Self::Disband { .. } => Ok(()),
        }
    }
}

/// One family as the realm loads it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadedFamilyRow {
    /// Its rows.
    pub family: StoredFamily,
    /// Its warehouse, by slot.
    pub stash: Vec<StoredStashItem>,
    /// Its newest history entries, oldest first.
    pub logs: Vec<StoredFamilyLog>,
    /// Its newest warehouse history entries, oldest first.
    pub stash_logs: Vec<StoredStashLog>,
}

/// Every live family as the store holds it, and the number the next one takes.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct LoadedFamilyRows {
    /// The families not disbanded, by number.
    pub families: Vec<LoadedFamilyRow>,
    /// Above every family number stored (disbanded ones too).
    pub next_id: u64,
}

/// The table of the warehouse's escrow rows (`audit.realm`).
pub const STASH_TABLE: &str = "family_warehouse_items";

/// The escrow row of a warehouse item for the realm audit: its `ref` as the `sent` event's JSON text names it (none for
/// an item split inside the warehouse).
#[must_use]
pub(crate) fn escrow_row(item: ItemInstanceId, reference: u64) -> EscrowRow {
    EscrowRow {
        table: STASH_TABLE,
        item,
        reference: (reference != 0).then(|| reference.to_string()),
    }
}

/// The newest history entries a load reads per family.
pub const LOADED_LOGS: i64 = 200;

/// `family_warehouse_items.item_snapshot`: the whole item, as `items` stores it (its values, `lines` of the current
/// version), whether it stacks and its transfer reference.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Snapshot {
    item_id: u64,
    vnum: u32,
    amount: u16,
    rarity: i8,
    upgrade: u8,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    bound_to: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    expires_at: Option<i64>,
    lines_version: i16,
    lines: ItemLines,
    stacks: bool,
    reference: u64,
}

/// The `item_snapshot` of a warehouse item.
///
/// # Errors
/// [`RepoError::Unstorable`] when it does not serialize.
pub fn snapshot_json(item: &StoredStashItem) -> Result<String, RepoError> {
    let values = &item.item.values;
    serde_json::to_string(&Snapshot {
        item_id: item.item.id.get(),
        vnum: values.vnum.get(),
        amount: values.amount,
        rarity: values.rarity.get(),
        upgrade: values.upgrade,
        bound_to: values.bound_to.map(CharacterId::get),
        expires_at: values.expires_at.map(Timestamp::unix_micros),
        lines_version: ItemLines::VERSION,
        lines: values.lines.clone(),
        stacks: item.stacks,
        reference: item.reference,
    })
    .map_err(|_| RepoError::Unstorable {
        column: "family_warehouse_items.item_snapshot",
    })
}

/// A warehouse item of its slot and `item_snapshot`.
///
/// # Errors
/// [`RepoError::Corrupt`] when the snapshot does not read (or its lines are of a newer version).
pub fn snapshot_of(slot: u16, json: &str) -> Result<StoredStashItem, RepoError> {
    let corrupt = || RepoError::Corrupt {
        column: "family_warehouse_items.item_snapshot",
    };
    let s: Snapshot = serde_json::from_str(json).map_err(|_| corrupt())?;
    if !ItemLines::reads(s.lines_version) {
        return Err(corrupt());
    }
    let rarity = Rarity::new(s.rarity).ok_or_else(corrupt)?;
    Ok(StoredStashItem {
        slot,
        item: StoredItem {
            id: ItemInstanceId::new(s.item_id),
            place: crate::item::ItemPlace::Pocket(ids::Pocket::Main, 0),
            values: ItemValues {
                vnum: ItemVnum::new(s.vnum),
                amount: s.amount,
                rarity,
                upgrade: s.upgrade,
                bound_to: s.bound_to.map(CharacterId::new),
                expires_at: s.expires_at.map(Timestamp::from_unix_micros),
                lines: s.lines,
            },
        },
        stacks: s.stacks,
        reference: s.reference,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_warehouse_snapshot_reads_back_whole() {
        let mut values = ItemValues::new(ItemVnum::new(1002), 7);
        values.upgrade = 3;
        values.lines.fixed = true;
        let item = StoredStashItem {
            slot: 4,
            item: StoredItem {
                id: ItemInstanceId::new(99),
                place: crate::item::ItemPlace::Pocket(ids::Pocket::Main, 0),
                values,
            },
            stacks: true,
            reference: 1234,
        };
        let json = snapshot_json(&item).unwrap();
        assert_eq!(snapshot_of(4, &json).unwrap(), item);
        assert!(snapshot_of(4, "{}").is_err());
    }
}
