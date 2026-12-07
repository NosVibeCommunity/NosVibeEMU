//! Mail (`realm::mail`, `docs/spec/mail/`): the notes' cooldown and routing, the parcels' numbers per session, their
//! reservations and what a stored operation changes, and every mail message's text.

use ids::{ChannelId, CharacterId, Class, Gender, MapId};
use realm::text::{answer_of, answer_text, inbound_of, inbound_text};
use realm::{
    LoadedParcel, MailAnswer, MailDone, MailJob, MailNotice, MailRequest, NoteContent, NoteLimits, NoteLine, NoteList,
    NoteLook, ParcelAction, ParcelLine, ParcelOp, ParcelRow, Presence, Profile, Realm, RealmAnswer, RealmAnswerKind,
    RealmInbound, RealmOp, RealmOpId, RealmOutbound, RealmRecording, RealmRequest, RealmWrite, Refusal, SendNote,
    SentNote, Tick, WriteResult,
};

fn c(id: u64) -> CharacterId {
    CharacterId::new(id)
}

fn enter(realm: &mut Realm, shard: u16, id: u64, name: &str) -> Vec<RealmOutbound> {
    realm.handle(
        RealmInbound::Request {
            shard,
            request: RealmRequest::Presence(Presence::Entered {
                character: c(id),
                profile: Box::new(Profile {
                    name: name.into(),
                    channel: ChannelId::new(u8::try_from(shard + 1).unwrap()),
                    map: MapId::new(1),
                    level: 1,
                    hero_level: 0,
                    class: Class::Adventurer,
                    gender: Gender::Male,
                    options: 0,
                    muted_until: None,
                    family: None,
                }),
            }),
        },
        Tick(0),
    )
}

fn mail(realm: &mut Realm, shard: u16, request: MailRequest, at: u64) -> Vec<RealmOutbound> {
    realm.handle(
        RealmInbound::Request {
            shard,
            request: RealmRequest::Mail(request),
        },
        Tick(at),
    )
}

fn parcel(id: u64, vnum: u32) -> LoadedParcel {
    LoadedParcel {
        id,
        sender_name: "Root".into(),
        gift_type: 4,
        created_at: 1_000,
        vnum,
        amount: 2,
        item: format!("id={} vnum={vnum} amount=2", id + 100).into(),
    }
}

fn look() -> NoteLook {
    NoteLook {
        class: 1,
        gender: 1,
        hair_style: 2,
        hair_color: 3,
        equipment: "-1.12.-1".into(),
    }
}

fn send(from: u64, to: &str) -> MailRequest {
    MailRequest::SendNote(Box::new(SendNote {
        from: c(from),
        to: to.into(),
        title: "Hi you".into(),
        message: "a: b, c=d+e%".into(),
        look: look(),
        sent_at: 7,
        cooldown_ms: 5_000,
        limits: NoteLimits {
            max_inbox: 50,
            max_outbox: 50,
            block_blacklisted: true,
        },
    }))
}

/// Ada (1) on shard 0, Bo (2) on shard 1, Bo's parcels 10 and 11 loaded.
fn two() -> Realm {
    let mut realm = Realm::new();
    enter(&mut realm, 0, 1, "Ada");
    enter(&mut realm, 1, 2, "Bo");
    let out = realm.handle(
        RealmInbound::Mail(MailDone::Loaded {
            character: c(2),
            notes: Box::new([]),
            parcels: Box::new([parcel(10, 900), parcel(11, 12)]),
        }),
        Tick(0),
    );
    let lines: Vec<u16> = out
        .iter()
        .filter_map(|out| match out {
            RealmOutbound::ToShard {
                shard: 1,
                answer:
                    RealmAnswer::Mail(MailAnswer::Parcels {
                        parcels, login: true, ..
                    }),
            } => Some(parcels.iter().map(|p| p.fake).collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(lines, vec![1, 2], "numbered from 1 at the entry");
    realm
}

/// A second note within the cooldown is refused at once; after it, the note goes to the store.
#[test]
fn the_cooldown_is_the_realms() {
    let mut realm = two();
    assert!(matches!(
        mail(&mut realm, 0, send(1, "bo"), 1_000).as_slice(),
        [RealmOutbound::Mail(MailJob::SendNote(_))]
    ));
    assert_eq!(
        mail(&mut realm, 0, send(1, "bo"), 5_999),
        vec![RealmOutbound::ToShard {
            shard: 0,
            answer: RealmAnswer::Mail(MailAnswer::Notice {
                to: c(1),
                notice: MailNotice::Cooldown
            })
        }]
    );
    assert!(matches!(
        mail(&mut realm, 0, send(1, "bo"), 6_000).as_slice(),
        [RealmOutbound::Mail(MailJob::SendNote(_))]
    ));
}

/// A stored note goes to both sides on their shards (the sender's outbox, the receiver's inbox); one offline gets
/// nothing.
#[test]
fn a_sent_note_reaches_both_sides() {
    let mut realm = two();
    let sent = |receiver| {
        RealmInbound::Mail(MailDone::NoteSent {
            from: c(1),
            result: Ok(SentNote {
                id: 5,
                sender: c(1),
                receiver: c(receiver),
                sender_name: "Ada".into(),
                receiver_name: "Bo".into(),
                title: "Hi".into(),
                sent_at: 7,
            }),
        })
    };
    let out = realm.handle(sent(2), Tick(1));
    let to: Vec<(u16, NoteList, &str)> = out
        .iter()
        .filter_map(|out| match out {
            RealmOutbound::ToShard {
                shard,
                answer: RealmAnswer::Mail(MailAnswer::Note { line, .. }),
            } => Some((*shard, line.list, &*line.other)),
            _ => None,
        })
        .collect();
    assert_eq!(to, vec![(0, NoteList::Outbox, "Bo"), (1, NoteList::Inbox, "Ada")]);
    assert_eq!(
        realm.handle(sent(3), Tick(1)).len(),
        1,
        "the offline receiver gets nothing"
    );
}

/// A claim is reserved with the item whole, keyed by the parcel: a second claim is refused as taken, one from another
/// shard as absent, a number never given gets nothing; stored, the parcel leaves the list.
#[test]
fn a_claim_is_reserved_once() {
    let mut realm = two();
    let claim = |fake| MailRequest::Claim { character: c(2), fake };
    let out = mail(&mut realm, 1, claim(1), 1);
    let [
        RealmOutbound::ToShard {
            shard: 1,
            answer:
                RealmAnswer::Reserved {
                    op_id,
                    op: RealmOp::MailParcel(op),
                    ..
                },
        },
    ] = out.as_slice()
    else {
        panic!("{out:?}");
    };
    assert_eq!(
        (op.action, op.id, op.fake, &*op.item),
        (ParcelAction::Claim, 10, 1, "id=110 vnum=900 amount=2")
    );
    let op_id = *op_id;
    let refused = |why| {
        vec![RealmOutbound::ToShard {
            shard: 1,
            answer: RealmAnswer::Refused {
                character: c(2),
                kind: RealmAnswerKind::Mail,
                why,
            },
        }]
    };
    assert_eq!(
        mail(
            &mut realm,
            1,
            MailRequest::Delete {
                character: c(2),
                fake: 1
            },
            2
        ),
        refused(Refusal::Taken)
    );
    assert!(matches!(
        mail(&mut realm, 0, claim(2), 2).as_slice(),
        [RealmOutbound::ToShard {
            answer: RealmAnswer::Refused {
                why: Refusal::Absent,
                ..
            },
            ..
        }]
    ));
    assert!(mail(&mut realm, 1, claim(9), 2).is_empty());
    // Failed: kept; stored: final, the parcel gone from the list.
    realm.handle(
        RealmInbound::WriteDone {
            op: op_id,
            result: WriteResult::Failed,
        },
        Tick(3),
    );
    assert_eq!(mail(&mut realm, 1, claim(1), 4), refused(Refusal::Taken));
    realm.handle(
        RealmInbound::WriteDone {
            op: op_id,
            result: WriteResult::Stored,
        },
        Tick(5),
    );
    assert!(mail(&mut realm, 1, claim(1), 6).is_empty());
    assert_eq!(
        realm.mail().parcels_of(c(2)).map(|(fake, _)| fake).collect::<Vec<_>>(),
        vec![2]
    );
}

/// A game master's parcel: an online receiver is found by name at once, an offline one in the store; nobody is told;
/// stored, the receiver's parcels are read again and only the new one is listed, with the next number.
#[test]
fn a_parcel_is_made_for_its_receiver() {
    let mut realm = two();
    let make = |to: &str| MailRequest::Parcel {
        from: c(1),
        to: to.into(),
        vnum: 900,
        amount: 3,
    };
    let out = mail(&mut realm, 0, make("BO"), 1);
    let [
        RealmOutbound::ToShard {
            shard: 0,
            answer:
                RealmAnswer::Reserved {
                    op_id,
                    op: RealmOp::MailParcel(op),
                    ..
                },
        },
    ] = out.as_slice()
    else {
        panic!("{out:?}");
    };
    assert_eq!(
        (op.action, op.receiver, &*op.sender_name),
        (ParcelAction::Create, c(2), "Ada")
    );
    let op_id = *op_id;
    assert_eq!(
        mail(&mut realm, 0, make("Cy"), 1),
        vec![RealmOutbound::Mail(MailJob::Find {
            from: c(1),
            to: "Cy".into(),
            vnum: 900,
            amount: 3
        })]
    );
    let not_found = realm.handle(
        RealmInbound::Mail(MailDone::Found {
            from: c(1),
            receiver: None,
            vnum: 900,
            amount: 3,
        }),
        Tick(2),
    );
    assert!(matches!(
        not_found.as_slice(),
        [RealmOutbound::ToShard {
            answer: RealmAnswer::Mail(MailAnswer::Notice {
                notice: MailNotice::NotFound,
                ..
            }),
            ..
        }]
    ));
    assert_eq!(
        realm.handle(
            RealmInbound::WriteDone {
                op: op_id,
                result: WriteResult::Stored
            },
            Tick(3)
        ),
        vec![RealmOutbound::Mail(MailJob::Parcels { character: c(2) })]
    );
    let out = realm.handle(
        RealmInbound::Mail(MailDone::Parcels {
            character: c(2),
            parcels: Box::new([parcel(10, 900), parcel(11, 12), parcel(12, 900)]),
        }),
        Tick(4),
    );
    assert!(matches!(
        out.as_slice(),
        [RealmOutbound::ToShard {
            shard: 1,
            answer: RealmAnswer::Mail(MailAnswer::Parcels { parcels, login: false, .. }),
        }] if parcels.len() == 1 && parcels[0].fake == 3
    ));
}

/// Every mail message reads back from its text, every escaped character included.
#[test]
fn every_mail_message_reads_back() {
    let requests = [
        send(1, "B o"),
        MailRequest::OpenNote {
            character: c(1),
            list: NoteList::Outbox,
            id: 9,
        },
        MailRequest::DeleteNote {
            character: c(1),
            list: NoteList::Inbox,
            id: 9,
        },
        MailRequest::Claim {
            character: c(1),
            fake: 3,
        },
        MailRequest::Delete {
            character: c(1),
            fake: 4,
        },
        MailRequest::Parcel {
            from: c(1),
            to: "Bo".into(),
            vnum: 900,
            amount: 5,
        },
    ];
    for request in requests {
        let message = RealmInbound::Request {
            shard: 3,
            request: RealmRequest::Mail(request),
        };
        assert_eq!(
            inbound_of(&inbound_text(&message)).as_ref(),
            Some(&message),
            "{}",
            inbound_text(&message)
        );
    }
    let line = NoteLine {
        id: 1,
        list: NoteList::Inbox,
        opened: true,
        sent_at: -5,
        other: "Ada".into(),
        title: "t: i,t+l=e %".into(),
    };
    let content = Box::new(NoteContent {
        id: 2,
        list: NoteList::Outbox,
        look: look(),
        sender: "Ada".into(),
        title: "x y".into(),
        message: String::new().into(),
    });
    let done = [
        MailDone::Loaded {
            character: c(1),
            notes: Box::new([line.clone()]),
            parcels: Box::new([parcel(1, 2)]),
        },
        MailDone::Loaded {
            character: c(1),
            notes: Box::new([]),
            parcels: Box::new([]),
        },
        MailDone::NoteSent {
            from: c(1),
            result: Ok(SentNote {
                id: 3,
                sender: c(1),
                receiver: c(2),
                sender_name: "A".into(),
                receiver_name: "B".into(),
                title: "T T".into(),
                sent_at: 4,
            }),
        },
        MailDone::NoteSent {
            from: c(1),
            result: Err(MailNotice::OutboxFull),
        },
        MailDone::Opened {
            character: c(1),
            content: Some(content.clone()),
        },
        MailDone::Opened {
            character: c(1),
            content: None,
        },
        MailDone::Deleted {
            character: c(1),
            list: NoteList::Outbox,
            id: 3,
            done: true,
        },
        MailDone::Found {
            from: c(1),
            receiver: Some((c(2), "Bo".into())),
            vnum: 1,
            amount: 2,
        },
        MailDone::Found {
            from: c(1),
            receiver: None,
            vnum: 1,
            amount: 2,
        },
        MailDone::Parcels {
            character: c(1),
            parcels: Box::new([parcel(4, 5), parcel(6, 7)]),
        },
        MailDone::LoadFailed { character: c(1) },
    ];
    for done in done {
        let message = RealmInbound::Mail(done);
        assert_eq!(
            inbound_of(&inbound_text(&message)).as_ref(),
            Some(&message),
            "{}",
            inbound_text(&message)
        );
    }
    let op = ParcelOp {
        action: ParcelAction::Delete,
        id: 8,
        fake: 2,
        receiver: c(2),
        receiver_name: "Bo".into(),
        sender_name: "Root".into(),
        vnum: 1,
        amount: 1,
        item: "id=9 vnum=1 amount=1 shell=3:-:0,a:1:2:0".into(),
    };
    let answers = [
        MailAnswer::Notes {
            to: c(1),
            notes: Box::new([line.clone(), line.clone()]),
        },
        MailAnswer::Note { to: c(1), line },
        MailAnswer::Content { to: c(1), content },
        MailAnswer::NoteDeleted {
            to: c(1),
            list: NoteList::Inbox,
            id: 4,
        },
        MailAnswer::Parcels {
            to: c(1),
            parcels: Box::new([ParcelLine {
                fake: 1,
                gift_type: 4,
                created_at: 9,
                sender_name: "Root".into(),
                vnum: 900,
                amount: 3,
            }]),
            login: true,
        },
        MailAnswer::Notice {
            to: c(1),
            notice: MailNotice::Blacklisted,
        },
    ];
    for answer in answers {
        let answer = RealmAnswer::Mail(answer);
        assert_eq!(
            answer_of(&answer_text(&answer)).as_ref(),
            Some(&answer),
            "{}",
            answer_text(&answer)
        );
    }
    let reserved = RealmAnswer::Reserved {
        character: c(2),
        op_id: RealmOpId(4),
        op: RealmOp::MailParcel(Box::new(op)),
    };
    assert_eq!(answer_of(&answer_text(&reserved)).as_ref(), Some(&reserved));
    for write in [
        RealmWrite::MailParcelCreate(Box::new(ParcelRow {
            id: 1,
            receiver: c(2),
            sender_name: "Root".into(),
            gift_type: 4,
            created_at: 3,
            item: "id=4 vnum=5 amount=6".into(),
        })),
        RealmWrite::MailParcelClaim {
            parcel: 1,
            receiver: c(2),
            item: 3,
            at: -4,
        },
        RealmWrite::MailParcelDelete {
            parcel: 1,
            receiver: c(2),
            item: 3,
            at: 4,
        },
    ] {
        assert_eq!(realm::text::write_of(&realm::text::write_text(&write)), Some(write));
    }
}

/// A recording keeps the mail state (the cooldowns, the parcels and their numbers) and replays from it.
#[test]
fn a_recording_keeps_the_mail_state() {
    let mut realm = two();
    mail(&mut realm, 0, send(1, "Bo"), 10);
    realm.start_recording();
    mail(&mut realm, 0, send(1, "Bo"), 20);
    mail(
        &mut realm,
        1,
        MailRequest::Claim {
            character: c(2),
            fake: 2,
        },
        30,
    );
    let recording = realm.stop_recording().unwrap();
    let read = RealmRecording::from_text(&recording.to_text()).unwrap();
    assert_eq!(read, recording);
    read.replay().unwrap();
}

/// Review R1-4: a read of the receiver's parcels that started before a claim was stored (a new parcel's refresh) still
/// holds the claimed parcel; once the claim is stored it is never listed again (no second number, no claim of a
/// parcel the store no longer has).
#[test]
fn a_stale_read_never_lists_a_settled_parcel_again() {
    let mut realm = two();
    let out = mail(
        &mut realm,
        1,
        MailRequest::Claim {
            character: c(2),
            fake: 1,
        },
        1,
    );
    let Some(op_id) = out.iter().find_map(|o| match o {
        RealmOutbound::ToShard {
            answer: RealmAnswer::Reserved { op_id, .. },
            ..
        } => Some(*op_id),
        _ => None,
    }) else {
        panic!("{out:?}");
    };
    realm.handle(
        RealmInbound::WriteDone {
            op: op_id,
            result: WriteResult::Stored,
        },
        Tick(2),
    );
    // The refresh read before the claim was stored: parcels 10 (claimed), 11 (held) and 12 (new).
    let out = realm.handle(
        RealmInbound::Mail(MailDone::Parcels {
            character: c(2),
            parcels: Box::new([parcel(10, 900), parcel(11, 12), parcel(12, 5)]),
        }),
        Tick(3),
    );
    let listed: Vec<(u16, u32)> = out
        .iter()
        .filter_map(|o| match o {
            RealmOutbound::ToShard {
                answer: RealmAnswer::Mail(MailAnswer::Parcels { parcels, .. }),
                ..
            } => Some(parcels.iter().map(|p| (p.fake, p.vnum)).collect::<Vec<_>>()),
            _ => None,
        })
        .flatten()
        .collect();
    assert_eq!(listed, vec![(3, 5)], "only the new parcel, with the next number");
    let held: Vec<u64> = realm.mail().parcels_of(c(2)).map(|(_, p)| p.id).collect();
    assert_eq!(held, vec![11, 12]);
    // The entry's own read, late too: the same.
    realm.handle(
        RealmInbound::Mail(MailDone::Loaded {
            character: c(2),
            notes: Box::new([]),
            parcels: Box::new([parcel(10, 900), parcel(11, 12)]),
        }),
        Tick(4),
    );
    let held: Vec<u64> = realm.mail().parcels_of(c(2)).map(|(_, p)| p.id).collect();
    assert_eq!(held, vec![11]);
    // A recording keeps what is settled.
    realm.start_recording();
    let recording = realm.stop_recording().unwrap();
    let text = recording.to_text();
    assert!(text.contains("mail_settled 2 10"));
    assert_eq!(RealmRecording::from_text(&text).unwrap().to_text(), text);
}

/// PR #21 review: a mailbox the store could not read shows nothing (no notes, no parcel list: never an empty one) and
/// numbers no parcel to claim; the next entry reads it again.
#[test]
fn a_mailbox_that_failed_to_read_stays_unloaded() {
    let mut realm = Realm::new();
    enter(&mut realm, 0, 1, "Ada");
    let out = realm.handle(RealmInbound::Mail(MailDone::LoadFailed { character: c(1) }), Tick(1));
    assert!(out.is_empty(), "{out:?}");
    // Nothing to claim: the claim is refused as a number it does not know.
    let out = mail(
        &mut realm,
        0,
        MailRequest::Claim {
            character: c(1),
            fake: 1,
        },
        2,
    );
    assert!(
        !out.iter().any(|o| matches!(
            o,
            RealmOutbound::ToShard {
                answer: RealmAnswer::Reserved { .. },
                ..
            }
        )),
        "{out:?}"
    );
    // Entering again reads it again.
    realm.handle(
        RealmInbound::Request {
            shard: 0,
            request: RealmRequest::Presence(Presence::Left { character: c(1) }),
        },
        Tick(3),
    );
    let out = enter(&mut realm, 0, 1, "Ada");
    assert!(
        out.contains(&RealmOutbound::Mail(MailJob::Load { character: c(1) })),
        "{out:?}"
    );
}
