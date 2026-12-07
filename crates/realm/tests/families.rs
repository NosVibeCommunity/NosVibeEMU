//! Families on the realm (`docs/spec/families/families.md`, `warehouse.md`): founding as a durable operation, one
//! family per character, the rejoin cooldown, ranks and their limits, the rights, disbanding refused while the
//! warehouse holds items, the warehouse's plans, and the text form of every family message.

use ids::{ChannelId, CharacterId, Class, FamilyId, Gender, ItemInstanceId, MapId};
use realm::families::{MAX_STACK, name_allowed, plan};
use realm::family_msg::{
    Authority, FamiliesAnswer, FamiliesRequest, FamilyLimits, FamilyOp, FamilyRefusal, FamilyWindow, FamilyWrite,
    StashAction, StashItem,
};
use realm::{
    Presence, Profile, Realm, RealmAnswer, RealmInbound, RealmOp, RealmOutbound, RealmRequest, RealmWrite, Tick,
    WriteResult,
};
use std::collections::BTreeMap;

const HOUR: i64 = 3_600_000_000;

fn limits() -> FamilyLimits {
    FamilyLimits {
        capacity: 4,
        max_deputies: 2,
        cooldown: 24 * HOUR,
        max_logs: 20,
        max_stash_logs: 20,
    }
}

fn enter(realm: &mut Realm, id: u64, name: &str, options: u32) {
    enter_unloaded(realm, id, name, options);
    // Its relations read (none): the realm knows its blacklist.
    realm.handle(
        RealmInbound::Loaded {
            character: CharacterId::new(id),
            relations: Box::new([]),
        },
        Tick(0),
    );
}

/// A character entered whose relations the realm has not read yet.
fn enter_unloaded(realm: &mut Realm, id: u64, name: &str, options: u32) {
    realm.handle(
        RealmInbound::Request {
            shard: 0,
            request: RealmRequest::Presence(Presence::Entered {
                character: CharacterId::new(id),
                profile: Box::new(Profile {
                    name: name.into(),
                    channel: ChannelId::new(1),
                    map: MapId::new(7),
                    level: 10,
                    hero_level: 0,
                    class: Class::Swordsman,
                    gender: Gender::Female,
                    options,
                    muted_until: None,
                    family: None,
                }),
            }),
        },
        Tick(0),
    );
}

fn ask(realm: &mut Realm, request: FamiliesRequest) -> Vec<RealmOutbound> {
    realm.handle(
        RealmInbound::Request {
            shard: 0,
            request: RealmRequest::Families(Box::new(request)),
        },
        Tick(1),
    )
}

/// The family answers of a step, in order.
fn answers(out: &[RealmOutbound]) -> Vec<FamiliesAnswer> {
    out.iter()
        .filter_map(|o| match o {
            RealmOutbound::ToShard {
                answer: RealmAnswer::Families(answer),
                ..
            } => Some((**answer).clone()),
            _ => None,
        })
        .collect()
}

fn refusals(out: &[RealmOutbound]) -> Vec<FamilyRefusal> {
    answers(out)
        .into_iter()
        .filter_map(|a| match a {
            FamiliesAnswer::Refused { why, .. } => Some(why),
            _ => None,
        })
        .collect()
}

fn reserved(out: &[RealmOutbound]) -> Option<(realm::RealmOpId, FamilyOp)> {
    out.iter().find_map(|o| match o {
        RealmOutbound::ToShard {
            answer:
                RealmAnswer::Reserved {
                    op_id,
                    op: RealmOp::Family(op),
                    ..
                },
            ..
        } => Some((*op_id, (**op).clone())),
        _ => None,
    })
}

fn c(id: u64) -> CharacterId {
    CharacterId::new(id)
}

/// Founding Hearth with 1 (head), 2 and 3, stored.
fn founded() -> Realm {
    let mut realm = Realm::new();
    for (id, name) in [(1, "Head"), (2, "Two"), (3, "Three"), (4, "Four"), (5, "Five")] {
        enter(&mut realm, id, name, 0);
    }
    let out = ask(
        &mut realm,
        FamiliesRequest::Create {
            founder: c(1),
            name: "Hearth".into(),
            deputies: Box::new([c(2), c(3)]),
            faction: 1,
            fee: 1000,
            left: Box::new([None, None, None]),
            limits: limits(),
            wall: 0,
        },
    );
    let (op_id, op) = reserved(&out).expect("founding is reserved");
    let FamilyOp::Create { family, fee } = op else {
        panic!("{op:?}");
    };
    assert_eq!((fee, family.members.len(), family.id), (1000, 3, FamilyId::new(1)));
    // Nothing is a family until the founder's save is stored.
    assert!(realm.families().is_empty());
    realm.handle(
        RealmInbound::WriteDone {
            op: op_id,
            result: WriteResult::Stored,
        },
        Tick(2),
    );
    assert_eq!(realm.families().len(), 1);
    realm
}

#[test]
fn founding_is_final_only_when_stored_and_a_name_is_taken_without_case() {
    let mut realm = founded();
    let family = realm.families().by_name("hEARTH").unwrap();
    assert_eq!(family.head().unwrap().character, c(1));
    assert_eq!(family.deputies_except(c(0)), 2);
    // Another founding of the same name, or with a member of a family.
    let out = ask(
        &mut realm,
        FamiliesRequest::Create {
            founder: c(4),
            name: "HEARTH".into(),
            deputies: Box::new([c(5)]),
            faction: 2,
            fee: 1000,
            left: Box::new([None, None]),
            limits: limits(),
            wall: 0,
        },
    );
    assert_eq!(refusals(&out), [FamilyRefusal::NameTaken]);
    let out = ask(
        &mut realm,
        FamiliesRequest::Create {
            founder: c(4),
            name: "Other".into(),
            deputies: Box::new([c(2)]),
            faction: 2,
            fee: 1000,
            left: Box::new([None, None]),
            limits: limits(),
            wall: 0,
        },
    );
    assert_eq!(refusals(&out), [FamilyRefusal::MemberInFamily]);
}

#[test]
fn a_founding_abandoned_leaves_nothing_and_two_foundings_never_run_at_once() {
    let mut realm = Realm::new();
    for (id, name) in [(1, "A"), (2, "B"), (3, "C"), (4, "D")] {
        enter(&mut realm, id, name, 0);
    }
    let create = |founder, deputy, name: &str| FamiliesRequest::Create {
        founder: c(founder),
        name: name.into(),
        deputies: Box::new([c(deputy)]),
        faction: 1,
        fee: 1,
        left: Box::new([None, None]),
        limits: limits(),
        wall: 0,
    };
    let (op, _) = reserved(&ask(&mut realm, create(1, 2, "One"))).unwrap();
    assert_eq!(refusals(&ask(&mut realm, create(3, 4, "Two"))), [FamilyRefusal::Busy]);
    realm.handle(
        RealmInbound::WriteDone {
            op,
            result: WriteResult::Abandoned,
        },
        Tick(2),
    );
    assert!(realm.families().is_empty());
    assert!(reserved(&ask(&mut realm, create(3, 4, "Two"))).is_some());
}

#[test]
fn joining_checks_the_invitation_the_capacity_and_the_rejoin_cooldown() {
    let mut realm = founded();
    // An answer without an invitation does nothing.
    let answer = |wall, left| FamiliesRequest::Answer {
        character: c(4),
        inviter: c(1),
        accept: true,
        left,
        limits: limits(),
        wall,
    };
    assert!(ask(&mut realm, answer(0, None)).is_empty());
    let invite = FamiliesRequest::Invite {
        character: c(1),
        name: "four".into(),
        limits: limits(),
        wall: 0,
    };
    let out = ask(&mut realm, invite.clone());
    assert!(
        answers(&out)
            .iter()
            .any(|a| matches!(a, FamiliesAnswer::Invited { to, .. } if *to == c(4)
            ))
    );
    // Left a family an hour ago (its own ledger): too soon.
    let out = ask(&mut realm, answer(HOUR, Some(0)));
    assert_eq!(refusals(&out), [FamilyRefusal::Cooldown]);
    ask(&mut realm, invite.clone());
    ask(&mut realm, answer(25 * HOUR, Some(0)));
    assert_eq!(realm.families().of(c(4)).unwrap().members.len(), 4);
    // Full at 4 members.
    let out = ask(
        &mut realm,
        FamiliesRequest::Invite {
            character: c(1),
            name: "Five".into(),
            limits: limits(),
            wall: 0,
        },
    );
    assert_eq!(refusals(&out), [FamilyRefusal::Full]);
    // Four leaves: its cooldown starts on the realm.
    ask(
        &mut realm,
        FamiliesRequest::Leave {
            character: c(4),
            limits: limits(),
            wall: 30 * HOUR,
        },
    );
    assert_eq!(realm.families().left_at(c(4)), Some(30 * HOUR));
    ask(&mut realm, invite);
    let out = ask(&mut realm, answer(31 * HOUR, None));
    assert_eq!(refusals(&out), [FamilyRefusal::Cooldown]);
}

#[test]
fn an_invitation_is_refused_when_the_invited_blocks_them() {
    let mut realm = founded();
    enter(&mut realm, 9, "Blocker", realm::families::FAMILY_REQUEST_BLOCKED);
    let out = ask(
        &mut realm,
        FamiliesRequest::Invite {
            character: c(1),
            name: "Blocker".into(),
            limits: limits(),
            wall: 0,
        },
    );
    assert_eq!(refusals(&out), [FamilyRefusal::Blocked]);
}

#[test]
fn ranks_keep_one_head_and_at_most_two_deputies() {
    let mut realm = founded();
    let invite = FamiliesRequest::Invite {
        character: c(1),
        name: "Four".into(),
        limits: limits(),
        wall: 0,
    };
    ask(&mut realm, invite);
    ask(
        &mut realm,
        FamiliesRequest::Answer {
            character: c(4),
            inviter: c(1),
            accept: true,
            left: None,
            limits: limits(),
            wall: 0,
        },
    );
    let rank = |by, target, authority, confirmed| FamiliesRequest::Rank {
        character: c(by),
        target: c(target),
        authority,
        confirmed,
        limits: limits(),
        wall: 0,
    };
    // A third deputy.
    assert_eq!(
        refusals(&ask(&mut realm, rank(1, 4, Authority::Deputy, false))),
        [FamilyRefusal::TooManyDeputies]
    );
    // A deputy names no deputy and cannot touch the head.
    assert_eq!(
        refusals(&ask(&mut realm, rank(2, 1, Authority::Member, false))),
        [FamilyRefusal::NotAllowed]
    );
    ask(&mut realm, rank(2, 4, Authority::Keeper, false));
    assert_eq!(
        realm.families().of(c(4)).unwrap().members[&c(4)].authority,
        Authority::Keeper
    );
    // The head hands over to a deputy only after the question.
    let out = ask(&mut realm, rank(1, 2, Authority::Head, false));
    assert!(
        answers(&out)
            .iter()
            .any(|a| matches!(a, FamiliesAnswer::ConfirmHead { .. }))
    );
    ask(&mut realm, rank(1, 2, Authority::Head, true));
    let family = realm.families().of(c(1)).unwrap();
    assert_eq!(family.head().unwrap().character, c(2));
    assert_eq!(family.members[&c(1)].authority, Authority::Deputy);
    // The head cannot leave.
    assert_eq!(
        refusals(&ask(
            &mut realm,
            FamiliesRequest::Leave {
                character: c(2),
                limits: limits(),
                wall: 0
            }
        )),
        [FamilyRefusal::HeadCannotLeave]
    );
}

#[test]
fn rights_take_the_client_action_numbers_by_rank() {
    let mut realm = founded();
    let rights = |rank, action, value| FamiliesRequest::Rights {
        character: c(1),
        rank,
        action,
        value,
        limits: limits(),
        wall: 0,
    };
    ask(&mut realm, rights(3, 1, 2));
    ask(&mut realm, rights(2, 0, 0));
    let r = realm.families().of(c(1)).unwrap().rights;
    assert_eq!((r.member_warehouse, r.keeper_invite), (2, false));
    // A member's action 2 does not exist; a flag of 2 does not fit.
    assert_eq!(refusals(&ask(&mut realm, rights(3, 2, 1))), [FamilyRefusal::NotAllowed]);
    assert_eq!(refusals(&ask(&mut realm, rights(2, 1, 2))), [FamilyRefusal::NotAllowed]);
}

/// `gmbr` shows an online member's class as it is now, not as it was when it came online (PR #21 review).
#[test]
fn the_members_list_shows_a_class_changed_since_coming_online() {
    let mut realm = founded();
    realm.handle(
        RealmInbound::Request {
            shard: 0,
            request: RealmRequest::Presence(Presence::Updated {
                character: c(2),
                profile: Box::new(Profile {
                    name: "Two".into(),
                    channel: ChannelId::new(1),
                    map: MapId::new(7),
                    level: 10,
                    hero_level: 0,
                    class: Class::Archer,
                    gender: Gender::Female,
                    options: 0,
                    muted_until: None,
                    family: Some(FamilyId::new(1)),
                }),
            }),
        },
        Tick(1),
    );
    let out = ask(
        &mut realm,
        FamiliesRequest::Window {
            character: c(1),
            window: FamilyWindow::Members,
            wall: 5,
        },
    );
    let classes: Vec<(u64, u8)> = answers(&out)
        .iter()
        .flat_map(|a| match a {
            FamiliesAnswer::Members { members, .. } => {
                members.iter().map(|(m, _)| (m.character.get(), m.class)).collect()
            }
            _ => Vec::new(),
        })
        .collect();
    assert!(classes.contains(&(2, Class::Archer.code())), "{classes:?}");
    assert!(classes.contains(&(1, Class::Swordsman.code())), "{classes:?}");
}

fn item(id: u64, vnum: u32, amount: u16, reference: u64) -> StashItem {
    item_with(id, vnum, amount, reference, 0, 0)
}

/// An item whose text is the shard's (number, definition, amount, rarity, upgrade, the bonus, binding, expiry, lines).
fn item_with(id: u64, vnum: u32, amount: u16, reference: u64, rarity: i8, upgrade: u8) -> StashItem {
    StashItem {
        id: ItemInstanceId::new(id),
        vnum,
        amount,
        stacks: true,
        reference,
        data: format!("{id},{vnum},{amount},{rarity},{upgrade},0,0,0,0,0,0,0,-,-,0").into(),
    }
}

/// Two stacks of one definition that differ in anything but their number and amount never merge (a merge keeps the
/// stack it lands on: the other's rarity, upgrade, binding or expiry would be lost), on a deposit or a move; nor does
/// an item that does not stack (one with lines).
#[test]
fn stacks_of_one_definition_but_other_properties_never_merge() {
    let mut stash = BTreeMap::new();
    stash.insert(0, item_with(10, 5, 3, 0, 0, 0));
    stash.insert(1, item_with(20, 5, 3, 0, 0, 2));
    let deposit = |item: StashItem| StashAction::Deposit {
        source: item.id,
        item,
        slot: 0,
        pocket: 1,
        from: 0,
    };
    // Same properties, another number and amount: merged.
    assert!(plan(&stash, &deposit(item_with(11, 5, 4, 0, 0, 0)), 3, [50, 51]).is_some());
    // Another rarity, another upgrade, a binding: refused.
    assert!(plan(&stash, &deposit(item_with(11, 5, 4, 0, 3, 0)), 3, [50, 51]).is_none());
    assert!(plan(&stash, &deposit(item_with(11, 5, 4, 0, 0, 2)), 3, [50, 51]).is_none());
    let mut bound = item_with(11, 5, 4, 0, 0, 0);
    bound.data = "11,5,4,0,0,0,0,0,0,0,0,0,+,7,-,0".into();
    assert!(plan(&stash, &deposit(bound), 3, [50, 51]).is_none());
    // An item that does not stack (lines), even with equal text.
    let mut lined = item_with(11, 5, 4, 0, 0, 0);
    lined.stacks = false;
    assert!(plan(&stash, &deposit(lined), 3, [50, 51]).is_none());
    // A text that does not read never merges.
    let mut odd = item_with(11, 5, 4, 0, 0, 0);
    odd.data = "x".into();
    assert!(plan(&stash, &deposit(odd), 3, [50, 51]).is_none());
    // A part moved onto a stack of other properties is refused; the whole stack swaps places.
    assert!(
        plan(
            &stash,
            &StashAction::Move {
                from: 0,
                amount: 1,
                to: 1
            },
            9,
            [50, 51]
        )
        .is_none()
    );
    let swap = plan(
        &stash,
        &StashAction::Move {
            from: 0,
            amount: 3,
            to: 1,
        },
        9,
        [50, 51],
    )
    .unwrap();
    assert_eq!(swap.after[0].item.as_ref().unwrap().id.get(), 20);
    assert_eq!(swap.after[1].item.as_ref().unwrap().amount, 3);
}

#[test]
fn a_deposit_merges_a_stack_and_a_withdrawal_splits_off_what_it_takes() {
    let mut stash = BTreeMap::new();
    stash.insert(0, item(10, 5, 9_000, 1));
    let deposit = |amount| StashAction::Deposit {
        item: item(11, 5, amount, 0),
        slot: 0,
        pocket: 1,
        from: 0,
        source: ItemInstanceId::new(11),
    };
    let merged = plan(&stash, &deposit(999), 3, [50, 51]).unwrap();
    let after = merged.after[0].item.as_ref().unwrap();
    // The stack keeps its number and its transfer.
    assert_eq!((after.id.get(), after.amount, after.reference), (10, MAX_STACK, 1));
    assert!(plan(&stash, &deposit(1_000), 3, [50, 51]).is_none());
    // Beyond the capacity.
    let far = StashAction::Deposit {
        item: item(11, 5, 1, 0),
        slot: 3,
        pocket: 1,
        from: 0,
        source: ItemInstanceId::new(11),
    };
    assert!(plan(&stash, &far, 3, [50, 51]).is_none());
    // Taking 4: the warehouse's stack keeps its number and its transfer, the 4 taken go out whole.
    let taken = plan(&stash, &StashAction::Withdraw { slot: 0, amount: 4 }, 3, [50, 51]).unwrap();
    assert_eq!(taken.taken.as_ref().unwrap().amount, 4);
    let rest = taken.after[0].item.as_ref().unwrap();
    assert_eq!((rest.id.get(), rest.amount, rest.reference), (10, 8_996, 1));
}

#[test]
fn a_move_splits_swaps_and_merges_but_never_merges_away_a_transferred_stack() {
    let mut stash = BTreeMap::new();
    stash.insert(0, item(10, 5, 10, 1));
    stash.insert(1, item(20, 5, 10, 2));
    stash.insert(2, item(30, 6, 1, 3));
    let moved = |from, amount, to| plan(&stash, &StashAction::Move { from, amount, to }, 9, [50, 51]);
    // A split into an empty slot: a new number, no transfer.
    let split = moved(0, 3, 5).unwrap();
    let new = split.after[1].item.as_ref().unwrap();
    assert_eq!((new.id.get(), new.amount, new.reference), (50, 3, 0));
    // A swap with another item.
    let swap = moved(0, 10, 2).unwrap();
    assert_eq!(swap.after[0].item.as_ref().unwrap().id.get(), 30);
    // A partial merge keeps both numbers.
    let merge = moved(0, 4, 1).unwrap();
    assert_eq!(merge.after[1].item.as_ref().unwrap().amount, 14);
    // A whole stack that came with a transfer is not merged away (its `sent` would lose its pair).
    assert!(moved(0, 10, 1).is_none());
}

#[test]
fn disbanding_is_refused_while_the_warehouse_holds_items() {
    let mut realm = founded();
    let out = ask(
        &mut realm,
        FamiliesRequest::Stash {
            character: c(1),
            action: StashAction::Deposit {
                item: item(77, 5, 3, 0),
                slot: 0,
                pocket: 1,
                from: 0,
                source: ItemInstanceId::new(77),
            },
            capacity: 3,
            fresh: [90, 91],
            limits: limits(),
            wall: 0,
        },
    );
    let (op, _) = reserved(&out).unwrap();
    // While the deposit is reserved, the family's other durable operations wait.
    let busy = ask(
        &mut realm,
        FamiliesRequest::Buy {
            character: c(1),
            vnum: 1282,
            price: 1,
            min_level: 1,
            requires: None,
        },
    );
    assert_eq!(refusals(&busy), [FamilyRefusal::Busy]);
    realm.handle(
        RealmInbound::WriteDone {
            op,
            result: WriteResult::Stored,
        },
        Tick(3),
    );
    let family = realm.families().of(c(1)).unwrap();
    assert_eq!((family.stash.len(), family.version), (1, 2));
    assert_eq!(family.stash[&0].reference, 91);
    let out = ask(
        &mut realm,
        FamiliesRequest::Disband {
            character: c(1),
            wall: 0,
        },
    );
    assert_eq!(refusals(&out), [FamilyRefusal::WarehouseNotEmpty]);
}

/// A disbanded family's name stays taken until the write-behind stored the disbanding (the store's unique name index
/// still holds the old row: a founding before would park its founder's save; PR #21 review), then is free.
#[test]
fn a_disbanded_name_is_free_only_once_the_disbanding_is_stored() {
    let mut realm = founded();
    let out = ask(
        &mut realm,
        FamiliesRequest::Disband {
            character: c(1),
            wall: 0,
        },
    );
    let disbands: Vec<FamilyId> = out
        .iter()
        .filter_map(|o| match o {
            RealmOutbound::Persist(write) => write.disbands(),
            _ => None,
        })
        .collect();
    assert_eq!(disbands, [FamilyId::new(1)]);
    assert!(realm.families().by_name("Hearth").is_none());
    let found = |realm: &mut Realm| {
        ask(
            realm,
            FamiliesRequest::Create {
                founder: c(4),
                name: "hearth".into(),
                deputies: Box::new([c(5)]),
                faction: 1,
                fee: 1000,
                left: Box::new([None, None]),
                limits: limits(),
                wall: 0,
            },
        )
    };
    assert_eq!(refusals(&found(&mut realm)), [FamilyRefusal::NameTaken]);
    // A recording started meanwhile keeps the name held, and the message that frees it.
    realm.start_recording();
    realm.handle(
        RealmInbound::FamilyDisbanded {
            family: FamilyId::new(1),
        },
        Tick(3),
    );
    found(&mut realm);
    let recording = realm.stop_recording().unwrap();
    let text = recording.to_text();
    assert!(text.contains("\nfamily_disbanding 1 hearth\n"), "{text}");
    let read = realm::RealmRecording::from_text(&text).unwrap();
    assert_eq!(read.to_text(), text);
    read.replay().unwrap();
    let mut realm = founded();
    ask(
        &mut realm,
        FamiliesRequest::Disband {
            character: c(1),
            wall: 0,
        },
    );
    // Another family's disbanding stored frees nothing.
    realm.handle(
        RealmInbound::FamilyDisbanded {
            family: FamilyId::new(9),
        },
        Tick(3),
    );
    assert_eq!(refusals(&found(&mut realm)), [FamilyRefusal::NameTaken]);
    realm.handle(
        RealmInbound::FamilyDisbanded {
            family: FamilyId::new(1),
        },
        Tick(4),
    );
    let out = found(&mut realm);
    assert!(refusals(&out).is_empty(), "{out:?}");
    assert!(reserved(&out).is_some());
}

#[test]
fn the_history_keeps_the_newest_entries() {
    let mut realm = founded();
    for day in 0..30 {
        ask(
            &mut realm,
            FamiliesRequest::Today {
                character: c(1),
                text: format!("day{day}").into(),
                day,
                limits: limits(),
                wall: i64::from(day),
            },
        );
    }
    let family = realm.families().of(c(1)).unwrap();
    assert_eq!(family.logs.len(), 20);
    assert_eq!(&*family.logs.back().unwrap().args[0], "day29");
    assert_eq!(&*family.logs.front().unwrap().args[0], "day10");
    let out = ask(
        &mut realm,
        FamiliesRequest::Window {
            character: c(1),
            window: FamilyWindow::History,
            wall: 0,
        },
    );
    assert!(answers(&out).iter().any(
        |a| matches!(a, FamiliesAnswer::History { logs, .. } if &*logs[0].args[0] == "day29"
        )
    ));
}

#[test]
fn family_names_are_three_to_twenty_of_the_allowed_characters() {
    assert!(name_allowed("Hearth_1-*", 3, 20));
    assert!(!name_allowed("ab", 3, 20));
    assert!(!name_allowed("with space", 3, 20));
    assert!(!name_allowed("ÄÖÜabc", 3, 20));
    assert!(!name_allowed("abcdefghijklmnopqrstu", 3, 20));
}

#[test]
fn family_messages_read_back_from_their_text() {
    let mut realm = founded();
    let out = ask(
        &mut realm,
        FamiliesRequest::Window {
            character: c(1),
            window: FamilyWindow::Members,
            wall: 5,
        },
    );
    for message in out {
        if let RealmOutbound::ToShard { answer, .. } = message {
            let text = realm::text::answer_text(&answer);
            assert_eq!(realm::text::answer_of(&text), Some(answer), "{text}");
        }
    }
    let request = RealmInbound::Request {
        shard: 0,
        request: RealmRequest::Families(Box::new(FamiliesRequest::Notice {
            character: c(1),
            text: "Hello, all: 100% =)".into(),
        })),
    };
    let text = realm::text::inbound_text(&request);
    assert_eq!(realm::text::inbound_of(&text), Some(request));
}

#[test]
fn a_recording_keeps_the_families_and_replays() {
    let mut realm = founded();
    realm.start_recording();
    ask(
        &mut realm,
        FamiliesRequest::Notice {
            character: c(1),
            text: "News".into(),
        },
    );
    let recording = realm.stop_recording().unwrap();
    let text = recording.to_text();
    let read = realm::RealmRecording::from_text(&text).unwrap();
    assert_eq!(read.to_text(), text);
    read.replay().unwrap();
}

fn invite(by: u64, name: &str, capacity: u16) -> FamiliesRequest {
    FamiliesRequest::Invite {
        character: c(by),
        name: name.into(),
        limits: FamilyLimits { capacity, ..limits() },
        wall: 0,
    }
}

fn accept(character: u64, inviter: u64) -> FamiliesRequest {
    FamiliesRequest::Answer {
        character: c(character),
        inviter: c(inviter),
        accept: true,
        left: None,
        // The joining member's shard knows no family: the base capacity only.
        limits: limits(),
        wall: 0,
    }
}

/// The family persisted rows of a step.
fn writes(out: &[RealmOutbound]) -> Vec<FamilyWrite> {
    out.iter()
        .filter_map(|o| match o {
            RealmOutbound::Persist(RealmWrite::Family(write)) => Some((**write).clone()),
            _ => None,
        })
        .collect()
}

/// Review R1-1: the answer is checked against the capacity the inviter's shard gave (its members upgrade), not the
/// base capacity the joining member's shard knows.
#[test]
fn an_upgraded_family_takes_members_beyond_the_base_capacity() {
    let mut realm = founded();
    ask(&mut realm, invite(1, "Four", 4));
    ask(&mut realm, accept(4, 1));
    assert_eq!(realm.families().of(c(1)).unwrap().members.len(), 4);
    // Full at the base capacity (4), but the family's members upgrade takes 5.
    ask(&mut realm, invite(1, "Five", 5));
    let out = ask(&mut realm, accept(5, 1));
    assert!(refusals(&out).is_empty(), "{out:?}");
    assert_eq!(realm.families().of(c(1)).unwrap().members.len(), 5);
}

/// Review R1-10: an invitation is refused while the realm has not read either side's blacklist; the answer checks
/// again the inviter's right, the invited character's option and the blacklists.
#[test]
fn an_answer_checks_the_invitation_again() {
    let mut realm = founded();
    enter_unloaded(&mut realm, 6, "Six", 0);
    assert_eq!(refusals(&ask(&mut realm, invite(1, "Six", 9))), [FamilyRefusal::Busy]);
    // The inviter lost the right to invite meanwhile (a keeper whose invite right was taken).
    ask(&mut realm, invite(1, "Four", 9));
    ask(&mut realm, accept(4, 1));
    let rank = FamiliesRequest::Rank {
        character: c(1),
        target: c(4),
        authority: Authority::Keeper,
        confirmed: false,
        limits: limits(),
        wall: 0,
    };
    ask(&mut realm, rank);
    ask(&mut realm, invite(4, "Five", 9));
    ask(
        &mut realm,
        FamiliesRequest::Rights {
            character: c(1),
            rank: 2,
            action: 0,
            value: 0,
            limits: limits(),
            wall: 0,
        },
    );
    assert_eq!(refusals(&ask(&mut realm, accept(5, 4))), [FamilyRefusal::NotAllowed]);
    // The invited character blocks family invitations now.
    ask(&mut realm, invite(1, "Five", 9));
    enter(&mut realm, 5, "Five", realm::families::FAMILY_REQUEST_BLOCKED);
    assert_eq!(refusals(&ask(&mut realm, accept(5, 1))), [FamilyRefusal::Blocked]);
    // A blacklist came between them.
    enter(&mut realm, 5, "Five", 0);
    ask(&mut realm, invite(1, "Five", 9));
    realm.handle(
        RealmInbound::Request {
            shard: 0,
            request: RealmRequest::Friends(realm::FriendsRequest::Block {
                from: c(5),
                target: c(1),
                max_blacklist: 50,
            }),
        },
        Tick(1),
    );
    assert_eq!(refusals(&ask(&mut realm, accept(5, 1))), [FamilyRefusal::Blacklisted]);
    assert!(realm.families().of(c(5)).is_none());
}

/// Review R1-3: a head handing the family over writes both rows in one write, the old head's first.
#[test]
fn a_hand_over_is_one_write_the_old_head_first() {
    let mut realm = founded();
    let out = ask(
        &mut realm,
        FamiliesRequest::Rank {
            character: c(1),
            target: c(2),
            authority: Authority::Head,
            confirmed: true,
            limits: limits(),
            wall: 0,
        },
    );
    let rows: Vec<(CharacterId, Authority)> = writes(&out)
        .into_iter()
        .filter_map(|w| match w {
            FamilyWrite::Members { members, .. } => {
                Some(members.iter().map(|m| (m.character, m.authority)).collect::<Vec<_>>())
            }
            FamilyWrite::Member { .. } => panic!("a member's row alone: {w:?}"),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(rows, vec![(c(1), Authority::Deputy), (c(2), Authority::Head)]);
}

/// Review R1-2: a deleted member leaves its family (its row deleted, a history line); a deleted head (made head
/// while its deletion ran) leaves its first deputy the head.
#[test]
fn a_deleted_character_leaves_its_family_never_headless() {
    let mut realm = founded();
    assert!(realm.families().is_head(c(1)));
    assert!(!realm.families().is_head(c(2)));
    let out = realm.handle(RealmInbound::CharacterDeleted { character: c(3), at: 7 }, Tick(3));
    assert!(writes(&out).contains(&FamilyWrite::Member {
        family: FamilyId::new(1),
        character: c(3),
        member: None,
    }));
    let family = realm.families().of(c(1)).unwrap();
    assert_eq!(family.members.len(), 2);
    assert_eq!(
        (family.logs.back().unwrap().kind, &*family.logs.back().unwrap().actor),
        (10, "Three")
    );
    assert!(realm.families().of(c(3)).is_none());
    realm.handle(RealmInbound::CharacterDeleted { character: c(1), at: 8 }, Tick(4));
    let family = realm.families().of(c(2)).unwrap();
    assert_eq!(family.head().unwrap().character, c(2));
    assert_eq!(family.members.len(), 1);
}

/// Review R1-11: a jump of several levels gives every level passed its experience and its history line.
#[test]
fn a_jump_of_levels_misses_no_award() {
    let mut realm = founded();
    ask(
        &mut realm,
        FamiliesRequest::Progressed {
            character: c(1),
            level: 41,
            hero_level: 2,
            level_awards: Box::new([(30, 600), (40, 800)]),
            hero_awards: Box::new([(1, 20), (2, 40)]),
            levels: Box::new([0, 100_000]),
            limits: limits(),
            wall: 0,
        },
    );
    let family = realm.families().of(c(1)).unwrap();
    assert_eq!(family.experience, 600 + 800 + 20 + 40);
    let lines: Vec<(u8, &str)> = family.logs.iter().map(|l| (l.kind, &*l.args[0])).collect();
    assert_eq!(lines, vec![(6, "30"), (6, "40"), (14, "1"), (14, "2")]);
    // The levels the realm knows give nothing again.
    ask(
        &mut realm,
        FamiliesRequest::Progressed {
            character: c(1),
            level: 42,
            hero_level: 2,
            level_awards: Box::new([(30, 600), (40, 800)]),
            hero_awards: Box::new([(1, 20), (2, 40)]),
            levels: Box::new([0, 100_000]),
            limits: limits(),
            wall: 0,
        },
    );
    assert_eq!(realm.families().of(c(1)).unwrap().experience, 1_460);
}

/// Reviews R1-15, R1-16, R1-17: `%Title` is the head's; a member's right is logged as 4 or 5; leaving trims the
/// history to the request's length.
#[test]
fn titles_rights_lines_and_a_leave_s_history() {
    let mut realm = founded();
    let title = |by| FamiliesRequest::Title {
        character: c(by),
        name: "Three".into(),
        title: 3,
    };
    assert_eq!(refusals(&ask(&mut realm, title(2))), [FamilyRefusal::NotAllowed]);
    assert!(refusals(&ask(&mut realm, title(1))).is_empty());
    for (action, logged) in [(0, "4"), (1, "5")] {
        ask(
            &mut realm,
            FamiliesRequest::Rights {
                character: c(1),
                rank: 3,
                action,
                value: 1,
                limits: limits(),
                wall: 0,
            },
        );
        let last = realm.families().of(c(1)).unwrap().logs.back().unwrap().clone();
        assert_eq!((last.kind, &*last.args[1]), (8, logged));
    }
    assert_eq!(realm::families::right_logged(2, 4), 5);
    ask(
        &mut realm,
        FamiliesRequest::Leave {
            character: c(3),
            limits: FamilyLimits {
                max_logs: 2,
                ..limits()
            },
            wall: 0,
        },
    );
    assert_eq!(realm.families().of(c(1)).unwrap().logs.len(), 2);
}

/// Review R1-14: a family member's entry and exit are never refused by a full inbox.
#[test]
fn a_member_s_entry_is_never_refused() {
    let online = RealmRequest::Families(Box::new(FamiliesRequest::Online {
        character: c(1),
        online: true,
        wall: 0,
    }));
    assert!(online.is_never_refused());
    assert!(!RealmRequest::Families(Box::new(invite(1, "x", 1))).is_never_refused());
}
