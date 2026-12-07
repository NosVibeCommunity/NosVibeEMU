//! The realm coordinator (`docs/spec/realm/coordinator.md`): the directory, routing, reservations, fault containment
//! and the recording.

use ids::{ChannelId, CharacterId, Class, FamilyId, Gender, MapId};
use realm::{
    Deliver, PROBE_FAULT, Presence, Profile, Realm, RealmAnswer, RealmAnswerKind, RealmAudience, RealmInbound, RealmOp,
    RealmOpId, RealmOutbound, RealmRecording, RealmRequest, RealmWrite, Refusal, RelationChange, RelationType, Tick,
    WriteResult,
};

fn profile(name: &str, channel: u8, family: Option<u64>) -> Box<Profile> {
    Box::new(Profile {
        name: name.into(),
        channel: ChannelId::new(channel),
        map: MapId::new(1),
        level: 10,
        hero_level: 0,
        class: Class::Adventurer,
        gender: Gender::Male,
        options: 0,
        muted_until: None,
        family: family.map(FamilyId::new),
    })
}

fn request(shard: u16, request: RealmRequest) -> RealmInbound {
    RealmInbound::Request { shard, request }
}

fn enter(realm: &mut Realm, shard: u16, id: u64, name: &str, channel: u8, family: Option<u64>) {
    let out = realm.handle(
        request(
            shard,
            RealmRequest::Presence(Presence::Entered {
                character: CharacterId::new(id),
                profile: profile(name, channel, family),
            }),
        ),
        Tick(0),
    );
    // A first entry asks for the character's relations (task 8.3) and its mail (task 8.6), and is answered with
    // nothing else.
    assert!(
        out.iter().all(|out| matches!(out, RealmOutbound::Load(c) if *c == CharacterId::new(id))
            || matches!(out, RealmOutbound::Mail(realm::MailJob::Load { character }) if *character == CharacterId::new(id))),
        "a presence is answered with nothing but the load: {out:?}"
    );
}

/// Three characters on two shards (channels 1 and 2 on shard 0 and 1).
fn three() -> Realm {
    let mut realm = Realm::new();
    enter(&mut realm, 0, 1, "Alice", 1, Some(7));
    enter(&mut realm, 1, 2, "Bob", 2, Some(7));
    enter(&mut realm, 0, 3, "Carol", 1, None);
    realm
}

fn broadcast(realm: &mut Realm, audience: RealmAudience) -> Vec<(u16, Deliver)> {
    realm
        .handle(
            request(
                0,
                RealmRequest::Broadcast {
                    audience,
                    text: "msg 5 hello".into(),
                },
            ),
            Tick(1),
        )
        .into_iter()
        .map(|out| match out {
            RealmOutbound::ToShard {
                shard,
                answer: RealmAnswer::Deliver { to, text },
            } => {
                assert_eq!(&*text, "msg 5 hello");
                (shard, to)
            }
            other => panic!("not a delivery: {other:?}"),
        })
        .collect()
}

/// The directory finds a name without case, and a takeover's late leave from the old shard leaves the new entry.
#[test]
fn the_directory_finds_names_without_case_and_ignores_a_stale_leave() {
    let mut realm = three();
    assert_eq!(
        realm.directory().by_name("aLiCe").map(|(c, _)| c),
        Some(CharacterId::new(1))
    );
    // Alice enters on shard 1 (a channel move) before shard 0 reports her leave.
    enter(&mut realm, 1, 1, "Alice", 2, Some(7));
    realm.handle(
        request(
            0,
            RealmRequest::Presence(Presence::Left {
                character: CharacterId::new(1),
            }),
        ),
        Tick(2),
    );
    let entry = realm.directory().get(CharacterId::new(1)).unwrap();
    assert_eq!((entry.shard, entry.profile.channel), (1, ChannelId::new(2)));
    realm.handle(
        request(
            1,
            RealmRequest::Presence(Presence::MapChanged {
                character: CharacterId::new(1),
                map: MapId::new(145),
            }),
        ),
        Tick(3),
    );
    assert_eq!(
        realm.directory().get(CharacterId::new(1)).unwrap().profile.map,
        MapId::new(145)
    );
    realm.handle(
        request(
            1,
            RealmRequest::Presence(Presence::Left {
                character: CharacterId::new(1),
            }),
        ),
        Tick(4),
    );
    assert!(realm.directory().by_name("alice").is_none());
    assert_eq!(realm.directory().len(), 2);
}

/// Every audience resolves to one delivery per shard with someone in it, in shard order.
#[test]
fn audiences_resolve_to_one_delivery_per_shard() {
    let mut realm = three();
    let (alice, bob, carol) = (CharacterId::new(1), CharacterId::new(2), CharacterId::new(3));
    assert_eq!(
        broadcast(&mut realm, RealmAudience::All),
        vec![(0, Deliver::All), (1, Deliver::All)]
    );
    assert_eq!(
        broadcast(&mut realm, RealmAudience::AllExcept(alice)),
        vec![(0, Deliver::AllExcept(alice)), (1, Deliver::All)],
        "the upgrade's shout: everyone else, on every channel"
    );
    assert_eq!(
        broadcast(&mut realm, RealmAudience::Channel(ChannelId::new(2))),
        vec![(1, Deliver::Channel(ChannelId::new(2)))]
    );
    assert_eq!(
        broadcast(&mut realm, RealmAudience::Character(bob)),
        vec![(1, Deliver::Characters(Box::new([bob])))]
    );
    assert_eq!(
        broadcast(&mut realm, RealmAudience::Family(FamilyId::new(7))),
        vec![
            (0, Deliver::Characters(Box::new([alice]))),
            (1, Deliver::Characters(Box::new([bob])))
        ]
    );
    assert!(
        broadcast(&mut realm, RealmAudience::Friends(carol)).is_empty(),
        "no friends known"
    );
    assert!(
        broadcast(&mut realm, RealmAudience::Character(CharacterId::new(99))).is_empty(),
        "offline"
    );
}

fn reserve(realm: &mut Realm, shard: u16, character: u64, key: u64, write: RealmWrite) -> Vec<RealmOutbound> {
    realm.handle(
        request(
            shard,
            RealmRequest::Reserve {
                character: CharacterId::new(character),
                op: RealmOp::Probe { key, write },
            },
        ),
        Tick(5),
    )
}

/// A reservation holds its key until its write is stored: a second operation on it is refused meanwhile, a failed
/// attempt keeps it, the stored one makes it final (and applies its effect), an abandoned one releases it.
#[test]
fn a_reservation_holds_its_key_until_its_write_is_stored() {
    let mut realm = three();
    let write = RealmWrite::Relations(Box::new([RelationChange {
        character: CharacterId::new(1),
        related: CharacterId::new(3),
        relation: Some(RelationType::Friend),
    }]));
    let out = reserve(&mut realm, 0, 1, 42, write.clone());
    let [
        RealmOutbound::ToShard {
            shard: 0,
            answer: RealmAnswer::Reserved { op_id, op, .. },
        },
    ] = out.as_slice()
    else {
        panic!("{out:?}");
    };
    assert_eq!(op.write(), &write);
    let op_id = *op_id;
    // Bob, on shard 1, wants the same key: taken, answered on his shard.
    assert_eq!(
        reserve(&mut realm, 1, 2, 42, RealmWrite::None),
        vec![RealmOutbound::ToShard {
            shard: 1,
            answer: RealmAnswer::Refused {
                character: CharacterId::new(2),
                kind: RealmAnswerKind::Probe,
                why: Refusal::Taken
            }
        }]
    );
    let done = |result| RealmInbound::WriteDone { op: op_id, result };
    assert!(realm.handle(done(WriteResult::Failed), Tick(6)).is_empty());
    assert_eq!(realm.reservations().get(op_id).unwrap().attempts, 1, "kept, sent again");
    assert!(realm.handle(done(WriteResult::Stored), Tick(7)).is_empty());
    assert!(realm.reservations().is_empty());
    assert_eq!(realm.reservations().finalized(), 1);
    assert_eq!(
        realm.relations().get(CharacterId::new(1), CharacterId::new(3)),
        Some(RelationType::Friend),
        "the stored write's effect"
    );
    // Friends now reach Carol.
    assert_eq!(
        broadcast(&mut realm, RealmAudience::Friends(CharacterId::new(1))),
        vec![(0, Deliver::Characters(Box::new([CharacterId::new(3)])))]
    );
    // An abandoned one is released: the key is free again.
    let out = reserve(&mut realm, 1, 2, 42, RealmWrite::None);
    let [
        RealmOutbound::ToShard {
            answer: RealmAnswer::Reserved { op_id, .. },
            ..
        },
    ] = out.as_slice()
    else {
        panic!("{out:?}");
    };
    realm.handle(
        RealmInbound::WriteDone {
            op: *op_id,
            result: WriteResult::Abandoned,
        },
        Tick(8),
    );
    assert!(realm.reservations().is_empty());
    assert_eq!(realm.reservations().finalized(), 1);
}

/// A panic while the realm handles a request is contained: its reservation is released, the requester is answered
/// "failed", the fault is reported, and the realm goes on.
#[test]
fn a_fault_releases_the_requests_reservation_and_the_realm_goes_on() {
    let mut realm = three();
    let out = reserve(&mut realm, 0, 1, PROBE_FAULT, RealmWrite::None);
    assert_eq!(
        out.first(),
        Some(&RealmOutbound::ToShard {
            shard: 0,
            answer: RealmAnswer::Refused {
                character: CharacterId::new(1),
                kind: RealmAnswerKind::Probe,
                why: Refusal::Failed
            }
        })
    );
    let Some(RealmOutbound::Fault(fault)) = out.get(1) else {
        panic!("{out:?}");
    };
    assert_eq!((fault.during, fault.released.len()), ("reserve", 1));
    assert!(fault.message.contains("probe"));
    assert!(realm.reservations().is_empty(), "released");
    assert_eq!(realm.stats().faults, 1);
    assert!(matches!(
        reserve(&mut realm, 0, 1, 1, RealmWrite::None).as_slice(),
        [RealmOutbound::ToShard {
            answer: RealmAnswer::Reserved {
                op_id: RealmOpId(2),
                ..
            },
            ..
        }]
    ));
}

/// The realm's recording is text that reads back as itself, and its replay does what the realm did.
#[test]
fn a_recording_reads_back_and_replays() {
    let mut realm = three();
    reserve(&mut realm, 0, 3, 9, RealmWrite::None);
    realm.start_recording();
    broadcast(&mut realm, RealmAudience::AllExcept(CharacterId::new(2)));
    reserve(&mut realm, 1, 2, 10, RealmWrite::None);
    reserve(&mut realm, 1, 2, 9, RealmWrite::None);
    realm.handle(
        RealmInbound::WriteDone {
            op: RealmOpId(1),
            result: WriteResult::Stored,
        },
        Tick(9),
    );
    enter(&mut realm, 1, 4, "Dan Te%st", 2, None);
    let recording = realm.stop_recording().unwrap();
    recording.replay().unwrap();
    let text = recording.to_text();
    let back = RealmRecording::from_text(&text).unwrap();
    assert_eq!(back, recording, "{text}");
    back.replay().unwrap();
    // An edited outcome is found.
    let edited = text.replacen("Taken", "Busy", 1);
    let edited = RealmRecording::from_text(&edited).unwrap();
    assert!(edited.replay().is_err());
}

/// Review R1-1: an operation is reserved only for a character in the world on the shard that asks; else it is refused
/// "absent" to that shard and nothing is held (nobody would save it, so it would never be released).
#[test]
fn an_operation_for_a_character_elsewhere_or_gone_is_refused() {
    let mut realm = three();
    let absent = |shard, character| {
        vec![RealmOutbound::ToShard {
            shard,
            answer: RealmAnswer::Refused {
                character: CharacterId::new(character),
                kind: RealmAnswerKind::Probe,
                why: Refusal::Absent,
            },
        }]
    };
    assert_eq!(
        reserve(&mut realm, 1, 1, 5, RealmWrite::None),
        absent(1, 1),
        "Alice is on shard 0"
    );
    assert_eq!(reserve(&mut realm, 0, 99, 5, RealmWrite::None), absent(0, 99), "nobody");
    realm.handle(
        request(
            0,
            RealmRequest::Presence(Presence::Left {
                character: CharacterId::new(3),
            }),
        ),
        Tick(6),
    );
    assert_eq!(
        reserve(&mut realm, 0, 3, 5, RealmWrite::None),
        absent(0, 3),
        "Carol left"
    );
    assert!(realm.reservations().is_empty());
    assert_eq!(realm.stats().refused, 3);
}
