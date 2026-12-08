//! Between the realm's family types (`realm::family_msg`) and the store's (`persistence`'s family rows), D163, D164:
//! the rows a family write changes, and the families the realm loads at its start. A warehouse item travels as its
//! text (`game_api::stash`) in the realm and as a stored item in the store.

use crate::convert::{item_of_row, row_of_item};
use ids::Pocket;
use persistence::{
    FamilyWriteRow, ItemPlace as StoredPlace, LoadedFamilyRows, StoredFamily, StoredFamilyLog, StoredFamilyMember,
    StoredFamilyRights, StoredStashItem, StoredStashLog, Timestamp,
};
use realm::family_msg::{
    Authority, FamilyLog, FamilyRights, FamilyRow, FamilyWrite, LoadedFamilies, LoadedFamily, Member, StashItem,
    StashLog, StashSlot,
};
use world::items::ItemPlace;

const fn at(wall: i64) -> Timestamp {
    Timestamp::from_unix_micros(wall)
}

fn rights(r: &FamilyRights) -> StoredFamilyRights {
    StoredFamilyRights {
        keeper_invite: r.keeper_invite,
        keeper_notice: r.keeper_notice,
        keeper_shout: r.keeper_shout,
        keeper_history: r.keeper_history,
        keeper_warehouse: i16::from(r.keeper_warehouse),
        member_history: r.member_history,
        member_warehouse: i16::from(r.member_warehouse),
    }
}

fn rights_of(r: &StoredFamilyRights) -> FamilyRights {
    FamilyRights {
        keeper_invite: r.keeper_invite,
        keeper_notice: r.keeper_notice,
        keeper_shout: r.keeper_shout,
        keeper_history: r.keeper_history,
        keeper_warehouse: u8::try_from(r.keeper_warehouse).unwrap_or(0),
        member_history: r.member_history,
        member_warehouse: u8::try_from(r.member_warehouse).unwrap_or(0),
    }
}

fn member(m: &Member) -> StoredFamilyMember {
    StoredFamilyMember {
        character: m.character,
        authority: i16::from(m.authority.code()),
        title: i16::from(m.title),
        daily_message: m.daily_message.to_string(),
        daily_message_day: i32::try_from(m.daily_message_day).unwrap_or(i32::MAX),
        experience: m.experience,
        joined_at: at(m.joined_at),
        last_online_at: at(m.last_online_at),
        name: m.name.to_string(),
        level: m.level,
        hero_level: m.hero_level,
        class: m.class,
        gender: m.gender,
    }
}

fn member_of(m: &StoredFamilyMember) -> Member {
    Member {
        character: m.character,
        name: m.name.as_str().into(),
        authority: Authority::from_code(u8::try_from(m.authority).unwrap_or(3)).unwrap_or(Authority::Member),
        title: u8::try_from(m.title).unwrap_or(0),
        level: m.level,
        hero_level: m.hero_level,
        class: m.class,
        gender: m.gender,
        daily_message: m.daily_message.as_str().into(),
        daily_message_day: u32::try_from(m.daily_message_day).unwrap_or(0),
        experience: m.experience,
        joined_at: m.joined_at.unix_micros(),
        last_online_at: m.last_online_at.unix_micros(),
    }
}

fn family(row: &FamilyRow) -> StoredFamily {
    StoredFamily {
        id: row.id,
        name: row.name.to_string(),
        level: i16::from(row.level),
        experience: row.experience,
        faction: i16::from(row.faction),
        head_gender: i16::from(row.head_gender),
        notice: row.notice.to_string(),
        rights: rights(&row.rights),
        version: row.version,
        upgrades: row.upgrades.to_vec(),
        members: row.members.iter().map(member).collect(),
    }
}

fn log(l: &FamilyLog) -> StoredFamilyLog {
    StoredFamilyLog {
        kind: i16::from(l.kind),
        actor: l.actor.to_string(),
        args: l.args.clone().map(|a| a.to_string()),
        at: at(l.at),
    }
}

fn stash_log(l: &StashLog) -> StoredStashLog {
    StoredStashLog {
        withdraw: l.withdraw,
        actor: l.actor.to_string(),
        vnum: l.vnum,
        amount: l.amount,
        at: at(l.at),
    }
}

/// A warehouse item as the store keeps it: `None` when its text does not read (never: the shard wrote it).
fn stash_item(slot: u16, item: &StashItem) -> Option<StoredStashItem> {
    // The realm's number and amount win over the text's: the text is the item as it left its character, and a merge,
    // a split or a part withdrawn changes them in the warehouse (a split part stored under the text's number would
    // take the number of the stack it came from).
    let mut instance = game_api::stash::item_of_text(&item.data)?;
    instance.id = item.id;
    instance.amount = item.amount;
    Some(StoredStashItem {
        slot,
        item: row_of_item(ItemPlace::Pocket(Pocket::Main, 0), &instance),
        stacks: item.stacks,
        reference: item.reference,
    })
}

/// A warehouse item as the realm keeps it.
fn stash_item_of(stored: &StoredStashItem) -> StashItem {
    let item = StoredStashItem {
        item: persistence::StoredItem {
            place: StoredPlace::Pocket(Pocket::Main, 0),
            ..stored.item.clone()
        },
        ..stored.clone()
    };
    let (_, instance) = item_of_row(&item.item);
    StashItem {
        id: instance.id,
        vnum: instance.vnum.get(),
        amount: instance.amount,
        // A row stored before items with lines were kept from stacking says so now.
        stacks: item.stacks && instance.lines.is_none(),
        reference: item.reference,
        data: game_api::stash::item_text(&instance),
    }
}

/// A family write as the store takes it.
pub(crate) fn family_write(write: &FamilyWrite) -> FamilyWriteRow {
    match write {
        FamilyWrite::Create { family: row } => FamilyWriteRow::Create(family(row)),
        FamilyWrite::Upgrade { family, version, vnum } => FamilyWriteRow::Upgrade {
            family: *family,
            version: *version,
            vnum: *vnum,
        },
        FamilyWrite::Stash {
            family,
            version,
            slots,
            log,
            max_logs,
        } => FamilyWriteRow::Stash {
            family: *family,
            version: *version,
            slots: slots
                .iter()
                .map(|StashSlot { slot, item }| (*slot, item.as_ref().and_then(|item| stash_item(*slot, item))))
                .collect(),
            log: log.as_ref().map(stash_log),
            max_logs: *max_logs,
        },
        FamilyWrite::Family {
            family,
            level,
            experience,
            faction,
            head_gender,
            notice,
            rights: r,
        } => FamilyWriteRow::Family {
            family: *family,
            level: i16::from(*level),
            experience: *experience,
            faction: i16::from(*faction),
            head_gender: i16::from(*head_gender),
            notice: notice.to_string(),
            rights: rights(r),
        },
        FamilyWrite::Member {
            family,
            character,
            member: m,
        } => FamilyWriteRow::Member {
            family: *family,
            character: *character,
            member: m.as_ref().map(member),
        },
        FamilyWrite::Members { family, members } => FamilyWriteRow::Members {
            family: *family,
            members: members.iter().map(member).collect(),
        },
        FamilyWrite::Log {
            family,
            log: l,
            max_logs,
        } => FamilyWriteRow::Log {
            family: *family,
            log: log(l),
            max_logs: *max_logs,
        },
        FamilyWrite::Disband { family, at: wall } => FamilyWriteRow::Disband {
            family: *family,
            at: at(*wall),
        },
    }
}

/// The families as the realm takes them at its start.
pub(crate) fn loaded_families(rows: &LoadedFamilyRows) -> LoadedFamilies {
    LoadedFamilies {
        families: rows
            .families
            .iter()
            .map(|loaded| {
                let f = &loaded.family;
                LoadedFamily {
                    row: FamilyRow {
                        id: f.id,
                        name: f.name.as_str().into(),
                        level: u8::try_from(f.level).unwrap_or(1),
                        experience: f.experience,
                        faction: u8::try_from(f.faction).unwrap_or(0),
                        head_gender: u8::try_from(f.head_gender).unwrap_or(0),
                        notice: f.notice.as_str().into(),
                        rights: rights_of(&f.rights),
                        version: f.version,
                        upgrades: f.upgrades.clone().into_boxed_slice(),
                        members: f.members.iter().map(member_of).collect(),
                    },
                    stash: loaded
                        .stash
                        .iter()
                        .map(|item| StashSlot {
                            slot: item.slot,
                            item: Some(stash_item_of(item)),
                        })
                        .collect(),
                    logs: loaded
                        .logs
                        .iter()
                        .map(|l| FamilyLog {
                            kind: u8::try_from(l.kind).unwrap_or(0),
                            actor: l.actor.as_str().into(),
                            args: l.args.clone().map(String::into_boxed_str),
                            at: l.at.unix_micros(),
                        })
                        .collect(),
                    stash_logs: loaded
                        .stash_logs
                        .iter()
                        .map(|l| StashLog {
                            withdraw: l.withdraw,
                            actor: l.actor.as_str().into(),
                            vnum: l.vnum,
                            amount: l.amount,
                            at: l.at.unix_micros(),
                        })
                        .collect(),
                }
            })
            .collect(),
        next_id: rows.next_id,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ids::{ItemInstanceId, ItemVnum};
    use world::items::ItemInstance;

    /// A warehouse item goes to the store and back unchanged (its text, its number, its reference).
    #[test]
    fn a_warehouse_item_round_trips_through_the_store_rows() {
        let mut instance = ItemInstance::new(ItemInstanceId::new(41), ItemVnum::new(1002), 7);
        instance.upgrade = 2;
        let item = StashItem {
            id: instance.id,
            vnum: 1002,
            amount: 7,
            stacks: true,
            reference: 9,
            data: game_api::stash::item_text(&instance),
        };
        let stored = stash_item(3, &item).unwrap();
        assert_eq!(stored.item.id, instance.id);
        assert_eq!(stash_item_of(&stored), item);
    }

    /// A part split off in the warehouse (or a stack merged, a part withdrawn) is stored with the realm's number and
    /// amount, not its text's: its text is still the stack's it came from (the bug the live warehouse scenario found:
    /// the split part took the stack's number, against `family_warehouse_items.item_id UNIQUE`).
    #[test]
    fn a_split_part_is_stored_under_its_own_number_and_amount() {
        let stack = ItemInstance::new(ItemInstanceId::new(41), ItemVnum::new(1002), 7);
        let part = StashItem {
            id: ItemInstanceId::new(90),
            vnum: 1002,
            amount: 2,
            stacks: true,
            reference: 0,
            data: game_api::stash::item_text(&stack),
        };
        let stored = stash_item(5, &part).unwrap();
        assert_eq!(
            (stored.item.id, stored.item.values.amount),
            (ItemInstanceId::new(90), 2)
        );
        let back = stash_item_of(&stored);
        assert_eq!((back.id, back.amount), (part.id, part.amount));
    }
}
