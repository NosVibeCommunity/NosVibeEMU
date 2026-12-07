//! Groups (`packets::groups`, D161; `docs/spec/social/groups.md`): the client's requests as it sends them, and the
//! server's lines as the reference servers write them, each read back.

use std::borrow::Cow;

use ids::CharacterId;
use packets::chat::ChatText;
use packets::companions::{PartyList, PartyMate, PstBuff};
use packets::entity::EntityRef;
use packets::groups::{
    GROUP_SPEAK, GroupIndex, GroupJoin, GroupLeave, GroupMemberStatus, GroupRequest, GroupSpeak, GroupTags,
    MemberBuffs, PartyEntries, PartyEntry, PartyMember,
};

use crate::support::{channel_packet, wire};

/// Every request type the client sends; there is no code 2, and the ID is a character's.
#[test]
fn pjoin_reads_every_request_type() {
    for (code, kind) in [
        (0, GroupRequest::Requested),
        (1, GroupRequest::Invited),
        (3, GroupRequest::Accepted),
        (4, GroupRequest::Declined),
        (5, GroupRequest::Sharing),
        (6, GroupRequest::AcceptedShare),
        (7, GroupRequest::DeclinedShare),
    ] {
        let line = format!("pjoin {code} 42");
        wire!(GroupJoin { kind, target: 42 }, &line, GroupJoin);
    }
    assert!(channel_packet::<GroupJoin>("pjoin 2 42").is_err(), "no code 2");
    assert!(channel_packet::<GroupJoin>("pjoin 1").is_err(), "no target");
    // The dialog's answer arrives with `^` between its fields.
    assert_eq!(
        channel_packet::<GroupJoin>("pjoin^3^42"),
        Ok(GroupJoin {
            kind: GroupRequest::Accepted,
            target: 42
        })
    );
    wire!(GroupLeave, "pleave", GroupLeave);
}

/// `pidx`: a group's number and its members in join order; `-1` and the player alone outside one.
#[test]
fn pidx_lists_the_members() {
    wire!(
        GroupIndex {
            group: 7,
            members: GroupTags(Cow::Borrowed(&[3, 1, 2])),
        },
        "pidx 7 1.3 1.1 1.2",
        GroupIndex<'_>
    );
    wire!(
        GroupIndex {
            group: -1,
            members: GroupTags(Cow::Borrowed(&[9])),
        },
        "pidx -1 1.9",
        GroupIndex<'_>
    );
    assert!(
        proto::decode_line::<GroupIndex<'_>>("pidx 7 2.3").is_err(),
        "a member is a player"
    );
}

/// `pst 1`: a member's bar, its buffs each after a space and nothing after the morph without one.
#[test]
fn pst_1_is_a_members_bar() {
    const BUFFS: [PstBuff; 2] = [PstBuff { card: 136, level: 1 }, PstBuff { card: 4002, level: 99 }];
    let status = |buffs: Option<MemberBuffs<'static>>| GroupMemberStatus {
        member: EntityRef::player(CharacterId::new(5)),
        slot: 4,
        hp_percent: 50,
        mp_percent: 100,
        hp: 110,
        mp: 60,
        class: 1,
        gender: 0,
        morph: 0,
        buffs,
    };
    wire!(status(None), "pst 1 5 4 50 100 110 60 1 0 0", GroupMemberStatus<'_>);
    wire!(
        status(Some(MemberBuffs(Cow::Borrowed(&BUFFS)))),
        "pst 1 5 4 50 100 110 60 1 0 0 136.1 4002.99",
        GroupMemberStatus<'_>
    );
}

/// `pinit` of a player with a partner in a group of two: the mate first, then every member (the player too) with the
/// group's number, 11 fields each.
#[test]
fn pinit_lists_mates_then_members() {
    let member = |character, slot, name| PartyMember {
        entity_kind: 1,
        character,
        slot,
        level: 10,
        name,
        group: 3,
        gender: 1,
        class: 2,
        morph: 0,
        hero_level: 0,
        unknown_10: 0,
    };
    let entries = [
        PartyEntry::Mate(PartyMate::new(8, 0, 42, "Berry", 317)),
        PartyEntry::Member(member(1, 3, "Ada")),
        PartyEntry::Member(member(2, 4, "Bo")),
    ];
    wire!(
        PartyList {
            count: 3,
            entries: Some(PartyEntries(Cow::Borrowed(&entries))),
        },
        "pinit 3 2|8|0|42|Berry|-1|317|1|0|1|0 1|1|3|10|Ada|3|1|2|0|0|0 1|2|4|10|Bo|3|1|2|0|0|0",
        PartyList<'_>
    );
    wire!(
        PartyList {
            count: 0,
            entries: None
        },
        "pinit 0",
        PartyList<'_>
    );
}

/// `spk 1 <id> 3 <name> <text>`: a group chat line, its text with its spaces.
#[test]
fn spk_is_a_group_line() {
    wire!(
        GroupSpeak {
            speaker: EntityRef::player(CharacterId::new(5)),
            kind: GROUP_SPEAK,
            name: "Ada",
            message: ChatText::new("hello there"),
        },
        "spk 1 5 3 Ada hello there",
        GroupSpeak<'_>
    );
}
