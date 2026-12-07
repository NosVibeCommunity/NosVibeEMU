//! Families (`packets::families`): the client's requests and the window's lines, against the reference servers'
//! layouts (with the client's `gmbr` join date: no stray `)`), and round trips.

use ids::CharacterId;
use packets::families::requests::{
    FamilyCreate, FamilyDisband, FamilyHistoryRequest, FamilyJoin, FamilyJoinKind, FamilyLeave, FamilyListRequest,
    FamilyManage, FamilyRankingRequest, FamilyRightsRequest, StashDeposit, StashEnd, StashHistoryRequest, StashMove,
    StashWithdraw, TodayRequest,
};
use packets::families::stash::{StashAll, StashEntry, StashHistory, StashLogEntry, StashSlotChanged};
use packets::families::window::{
    ConnectionState, ExperienceEntry, FamilyClear, FamilyConnection, FamilyExperience, FamilyHistory,
    FamilyHistoryChanged, FamilyHistoryMore, FamilyIndex, FamilyInfoLine, FamilyInfoNone, FamilyMembers,
    FamilyMessages, FamilyMissions, FamilyNamePrompt, FamilyShopList, FamilyShopRow, FamilyTag, FamilyUpgrades,
    JoinStamp, MemberEntry, MessageEntry, TodayOpen, UpgradeEntry,
};
use packets::families::{List, Word};
use packets::monsters::NpcTag;
use proto::Rest;

use crate::support::{channel_packet, round_trip, wire};

#[test]
fn the_client_requests() {
    assert_eq!(
        channel_packet::<FamilyCreate<'_>>("glmk Hearth").unwrap().name,
        "Hearth"
    );
    assert_eq!(channel_packet::<FamilyDisband>("glrm").unwrap().confirmed, None);
    assert_eq!(channel_packet::<FamilyDisband>("glrm 1").unwrap().confirmed, Some(1));
    let join = channel_packet::<FamilyJoin>("gjoin 2 42").unwrap();
    assert_eq!(
        (join.kind, join.inviter),
        (FamilyJoinKind::Accepted, CharacterId::new(42))
    );
    assert!(proto::decode_line::<FamilyJoin>("gjoin 3 42").is_err());
    assert_eq!(channel_packet::<FamilyLeave>("gleave").unwrap(), FamilyLeave);
    let list = channel_packet::<FamilyListRequest>("glist 0 2").unwrap();
    assert_eq!(list.kind, 2);
    let rights = channel_packet::<FamilyRightsRequest>("fauth 3 1 2").unwrap();
    assert_eq!((rights.rank, rights.action, rights.value), (3, 1, 2));
    let manage = channel_packet::<FamilyManage>("fmg 0 7 1").unwrap();
    assert_eq!(
        (manage.authority, manage.target, manage.confirmed),
        (0, CharacterId::new(7), Some(1))
    );
    assert_eq!(channel_packet::<FamilyManage>("fmg 2 7").unwrap().confirmed, None);
    channel_packet::<FamilyHistoryRequest>("fhis_cts").unwrap();
    channel_packet::<TodayRequest>("today_cts").unwrap();
    assert_eq!(channel_packet::<FamilyRankingRequest>("frank_cts 1").unwrap().kind, 1);
    let deposit = channel_packet::<StashDeposit>("f_deposit 1 3 5 0").unwrap();
    assert_eq!(
        (
            deposit.pocket,
            deposit.slot,
            deposit.amount,
            deposit.to,
            deposit.unknown
        ),
        (1, 3, 5, 0, None)
    );
    assert_eq!(
        channel_packet::<StashDeposit>("f_deposit 1 3 5 0 0").unwrap().unknown,
        Some(0)
    );
    let withdraw = channel_packet::<StashWithdraw>("f_withdraw 2 4").unwrap();
    assert_eq!((withdraw.slot, withdraw.amount), (2, 4));
    let moved = channel_packet::<StashMove>("f_repos 0 3 9").unwrap();
    assert_eq!((moved.from, moved.amount, moved.to), (0, 3, 9));
    channel_packet::<StashEnd>("f_stash_end").unwrap();
    channel_packet::<StashHistoryRequest>("fslog_cts").unwrap();
}

#[test]
fn the_map_tag_with_and_without_a_family() {
    wire!(
        FamilyIndex {
            kind: 1,
            character: CharacterId::new(5),
            family: FamilyTag(Some(3)),
            name: "Hearth(Head)",
            level: 2,
            unknown: Some("0|0|0"),
        },
        "gidx 1 5 3.-1 Hearth(Head) 2 0|0|0",
        FamilyIndex<'_>
    );
    wire!(
        FamilyIndex {
            kind: 1,
            character: CharacterId::new(5),
            family: FamilyTag(None),
            name: "-",
            level: 0,
            unknown: None,
        },
        "gidx 1 5 -1 - 0",
        FamilyIndex<'_>
    );
}

#[test]
fn the_information_line() {
    wire!(FamilyInfoNone, "ginfo", FamilyInfoNone);
    wire!(
        FamilyInfoLine {
            name: "Hearth",
            head: "Head",
            head_gender: 1,
            level: 2,
            experience: 40,
            span: 100,
            members: 3,
            capacity: 5,
            authority: 0,
            keeper_invite: true,
            keeper_notice: true,
            keeper_shout: false,
            keeper_history: true,
            keeper_warehouse: 1,
            member_history: true,
            member_warehouse: 0,
            notice: Some(Rest("Hello^all")),
        },
        "ginfo Hearth Head 1 2 40 100 3 5 0 1 1 0 1 1 1 0 Hello^all",
        FamilyInfoLine<'_>
    );
}

#[test]
fn the_members_have_no_stray_parenthesis_in_their_join_date() {
    let members = vec![
        MemberEntry {
            character: CharacterId::new(1),
            joined: JoinStamp(26_120_715),
            name: "Head",
            level: 30,
            class: 1,
            authority: 0,
            title: 0,
            online: true,
            hero_level: 0,
            hours_offline: -1,
        },
        MemberEntry {
            character: CharacterId::new(2),
            joined: JoinStamp(1_010_100),
            name: "Two",
            level: 12,
            class: 2,
            authority: 3,
            title: 4,
            online: false,
            hero_level: 0,
            hours_offline: 5,
        },
    ];
    wire!(
        FamilyMembers {
            kind: 0,
            members: Some(List(members)),
        },
        "gmbr 0 1|26120715|Head|30|1|0|0|1|0|-1 2|01010100|Two|12|2|3|4|0|0|5",
        FamilyMembers<'_>
    );
    wire!(FamilyMembers { kind: 0, members: None }, "gmbr 0", FamilyMembers<'_>);
}

#[test]
fn quotes_experience_and_connections() {
    let quote = Word::of("good day");
    assert_eq!(quote.0, "good\u{b}day");
    wire!(
        FamilyMessages {
            entries: Some(List(vec![MessageEntry {
                character: CharacterId::new(1),
                message: quote,
            }])),
        },
        "gmsg 1|good\u{b}day",
        FamilyMessages
    );
    wire!(
        FamilyExperience {
            entries: Some(List(vec![ExperienceEntry {
                character: CharacterId::new(1),
                experience: 600,
            }])),
        },
        "gexp 1|600",
        FamilyExperience
    );
    wire!(
        FamilyConnection {
            state: ConnectionState {
                character: CharacterId::new(2),
                online: true,
            },
        },
        "gcon 2|1",
        FamilyConnection
    );
}

#[test]
fn the_history_and_the_markers() {
    wire!(
        FamilyHistory {
            kind: 0,
            entries: Some(List(vec![Word("11|Head|Two|3".to_owned()), Word("5|2|4".to_owned())])),
        },
        "ghis 0 11|Head|Two|3 5|2|4",
        FamilyHistory
    );
    wire!(
        FamilyHistoryMore {
            entries: List(vec![Word("10|Two|9".to_owned())]),
        },
        "ghis 10|Two|9",
        FamilyHistoryMore
    );
    wire!(FamilyHistoryChanged, "fhis_stc", FamilyHistoryChanged);
    wire!(FamilyClear, "fclear", FamilyClear);
    wire!(TodayOpen, "today_stc", TodayOpen);
    wire!(FamilyMissions, "fmi", FamilyMissions);
    wire!(
        FamilyUpgrades {
            entries: Some(List(vec![UpgradeEntry { vnum: 9680, state: 0 }])),
        },
        "fmp 9680|0",
        FamilyUpgrades
    );
    wire!(FamilyUpgrades { entries: None }, "fmp", FamilyUpgrades);
    wire!(
        FamilyNamePrompt::FOUNDING,
        "inbox #glmk^ 14 1 191",
        FamilyNamePrompt<'_>
    );
}

#[test]
fn the_family_shop_lists_each_upgrade_with_its_state() {
    wire!(
        FamilyShopList {
            kind: NpcTag,
            npc: 11,
            unknown: 0,
            rows: Some(List(vec![
                FamilyShopRow {
                    vnum: 1280,
                    state: 1,
                    index: 0,
                },
                FamilyShopRow {
                    vnum: 1281,
                    state: 2,
                    index: 1,
                },
            ])),
        },
        "n_inv 2 11 0 1280|1|0 1281|2|1",
        FamilyShopList
    );
}

#[test]
fn the_warehouse_window() {
    let equipment = StashEntry {
        slot: 0,
        vnum: 1,
        pocket: 0,
        values: vec![1, 3, 5, 0],
    };
    let card = StashEntry {
        slot: 1,
        vnum: 50,
        pocket: 6,
        values: vec![2, 0, 0],
    };
    wire!(
        StashAll {
            capacity: 21,
            items: Some(List(vec![equipment, card])),
        },
        "f_stash_all 21 0.1.0.1.3.5.0 1.50.6.2.0.0",
        StashAll
    );
    wire!(
        StashAll {
            capacity: 3,
            items: None
        },
        "f_stash_all 3",
        StashAll
    );
    wire!(
        StashSlotChanged {
            entry: StashEntry::empty(4)
        },
        "f_stash 4.-1.0.0.0",
        StashSlotChanged
    );
    wire!(
        StashHistory {
            kind: -1,
            entries: Some(List(vec![StashLogEntry {
                withdraw: true,
                name: Word::of("Head"),
                vnum: 1002,
                amount: 3,
                hours: 0,
            }])),
        },
        "fslog_stc -1 1|Head|1002|3|0",
        StashHistory
    );
}

#[test]
fn round_trips() {
    round_trip!(FamilyCreate { name: "Abc-1" }, FamilyCreate<'_>);
    round_trip!(
        FamilyManage {
            authority: 1,
            target: CharacterId::new(9),
            confirmed: None
        },
        FamilyManage
    );
    round_trip!(
        StashWithdraw {
            slot: 1,
            amount: 2,
            unknown: Some(0)
        },
        StashWithdraw
    );
    round_trip!(
        StashMove {
            from: 1,
            amount: 2,
            to: 3,
            unknown: None
        },
        StashMove
    );
}
