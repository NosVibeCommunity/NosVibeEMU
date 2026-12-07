//! Mail (`packets::mail`): the note and parcel requests, read safely, and the lists, contents and outcomes as the
//! reference servers write them; round trips.

use packets::mail::{
    NoteText, ParcelAction, ParcelList, ParcelOutcome, ParcelResult, PostAction, PostContent, PostList, PostRemoved,
    stamp,
};

use crate::support::{channel_packet, round_trip, wire};

#[test]
fn a_note_is_read_with_its_spaces() {
    let send = channel_packet::<PostAction<'_>>("pst 1 1 0 0 0 Bob Hello\u{b}there How\u{b}are\u{b}you?").unwrap();
    assert_eq!((send.argument, send.list), (1, 1));
    let draft = send.draft().unwrap();
    assert_eq!(draft.receiver, "Bob");
    assert_eq!(draft.title, NoteText::new("Hello there"));
    assert_eq!(draft.message, NoteText::new("How are you?"));
}

/// The reference servers fail on a send without a message (`split[1]`): here the message is empty, and a send without
/// a title or a receiver is no note.
#[test]
fn a_short_send_never_fails() {
    let title_only = channel_packet::<PostAction<'_>>("pst 1 1 0 0 0 Bob Hi").unwrap();
    let draft = title_only.draft().unwrap();
    assert_eq!((draft.title.0.as_ref(), draft.message.0.as_ref()), ("Hi", ""));
    for line in ["pst 1 1 0 0 0 Bob", "pst 1 1 0 0 0", "pst 1 1 0", "pst 1 1 0 0"] {
        let packet = channel_packet::<PostAction<'_>>(line).unwrap();
        assert_eq!(packet.draft(), None, "{line}");
    }
    // Words after the message are part of it.
    let long = channel_packet::<PostAction<'_>>("pst 1 1 0 0 0 Bob T a b").unwrap();
    assert_eq!(long.draft().unwrap().message, NoteText::new("a b"));
}

#[test]
fn reads_and_deletes() {
    let read = channel_packet::<PostAction<'_>>("pst 3 2 41").unwrap();
    assert_eq!((read.argument, read.list, read.id, read.rest), (3, 2, 41, None));
    let delete = channel_packet::<PostAction<'_>>("pst 2 1 7").unwrap();
    assert_eq!((delete.argument, delete.list, delete.id), (2, 1, 7));
    assert!(proto::decode_line::<PostAction<'_>>("pst x 1 7").is_err());
    let claim = channel_packet::<ParcelAction>("pcl 2 3").unwrap();
    assert_eq!((claim.kind, claim.parcel), (2, 3));
    assert!(proto::decode_line::<ParcelAction>("pcl 2").is_err());
    assert!(proto::decode_line::<ParcelAction>("pcl 2 70000").is_err());
}

#[test]
fn the_lists_as_the_reference_servers_write_them() {
    wire!(
        PostList {
            kind: 1,
            list: 1,
            note: 12,
            unknown: 0,
            opened: false,
            sent: 2_612_071_530,
            other: "Ada",
            title: NoteText::new("Hello there"),
        },
        "post 1 1 12 0 0 2612071530 Ada Hello\u{b}there",
        PostList<'_>
    );
    wire!(
        PostRemoved {
            kind: 2,
            list: 2,
            note: 12
        },
        "post 2 2 12",
        PostRemoved
    );
    wire!(
        PostContent {
            kind: 5,
            list: 1,
            note: 12,
            unknown_1: 0,
            unknown_2: 0,
            class: 1,
            gender: 1,
            unknown_3: -1,
            unknown_4: 0,
            hair_style: 2,
            hair_color: 3,
            equipment: "-1.12.1.-1.-1.-1.-1.-1.-1.-1.-1",
            sender: "Ada",
            title: NoteText::new("Hi you"),
            message: NoteText::new("A long message"),
        },
        "post 5 1 12 0 0 1 1 -1 0 2 3 -1.12.1.-1.-1.-1.-1.-1.-1.-1.-1 Ada Hi\u{b}you A\u{b}long\u{b}message",
        PostContent<'_>
    );
    wire!(
        ParcelList {
            kind: 1,
            unknown_1: 1,
            parcel: 1,
            gift_type: 4,
            unknown_2: 0,
            created: 2_612_071_530,
            sender: "Admin",
            vnum: 1012,
            amount: 5,
            pocket: 2,
        },
        "parcel 1 1 1 4 0 2612071530 Admin 1012 5 2",
        ParcelList<'_>
    );
    for (outcome, code) in [
        (ParcelOutcome::Claimed, 2),
        (ParcelOutcome::NoSpace, 5),
        (ParcelOutcome::Deleted, 7),
    ] {
        wire!(
            ParcelResult {
                outcome,
                unknown: 1,
                parcel: 4
            },
            &format!("parcel {code} 1 4"),
            ParcelResult
        );
    }
}

#[test]
fn round_trips() {
    round_trip!(
        PostAction {
            argument: 1,
            list: 1,
            id: 0,
            rest: Some(proto::Rest("0 0 Bob Hi How\u{b}are"))
        },
        PostAction<'_>
    );
    round_trip!(ParcelAction { kind: 5, parcel: 9 }, ParcelAction);
}

/// `yyMMddHHmm` in UTC.
#[test]
fn stamps() {
    assert_eq!(stamp(0), 7_001_010_000);
    // 2026-12-07 15:30:59 UTC.
    assert_eq!(stamp(1_796_657_459_000_000), 2_612_071_530);
    // 2000-02-29 23:59, a leap day (the year's two digits are 00).
    assert_eq!(stamp(951_868_740_000_000), 2_292_359);
    // Before the epoch.
    assert_eq!(stamp(-60_000_000), 6_912_312_359);
}
