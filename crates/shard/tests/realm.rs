//! The shard's side of the realm (D153, `docs/spec/realm/coordinator.md`): presence reports, the realm's answers
//! (delivered text, an operation reserved or refused) and the barrier saves (D156, `docs/spec/economy/durability.md`
//! §6): a joint save of two players, a save with realm rows.

use crate::support::{CHANNEL, FIELD, Harness, TOWN, cell};
use game_api::realm::{
    Deliver, Presence, RealmAnswer, RealmAnswerKind, RealmOp, RealmOpId, RealmRequest, RealmWrite, Refusal,
};
use ids::CharacterId;
use shard::{Inbound, Outbound, Saved};
use world::SessionId;

const ONE: CharacterId = CharacterId::new(1);
const TWO: CharacterId = CharacterId::new(2);

fn two_players() -> Harness {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    h.enter(2, TOWN, cell(1, 0));
    h.take(1);
    h.take(2);
    h.take_outbound();
    h.take_realm();
    h
}

fn stored(h: &mut Harness, n: u64, version: u64) {
    h.handle(Inbound::SaveDone {
        character: CharacterId::new(n),
        session: SessionId::new(n),
        version,
        result: Ok(Saved::Stored(version)),
    });
}

#[test]
fn entering_moving_and_leaving_are_reported_to_the_realm() {
    let mut h = Harness::standard();
    h.enter(1, TOWN, cell(0, 0));
    let realm = h.take_realm();
    let [RealmRequest::Presence(Presence::Entered { character, profile })] = realm.as_slice() else {
        panic!("one entry report: {realm:?}");
    };
    assert_eq!(*character, ONE);
    assert_eq!(
        (&*profile.name, profile.channel, profile.map, profile.level),
        ("C1", CHANNEL, TOWN, 10)
    );
    h.send(1, &["go 2 1 1"]);
    assert_eq!(
        h.take_realm(),
        [RealmRequest::Presence(Presence::MapChanged {
            character: ONE,
            map: FIELD
        })]
    );
    h.exit(1);
    assert_eq!(
        h.take_realm(),
        [RealmRequest::Presence(Presence::Left { character: ONE })]
    );
}

#[test]
fn delivered_text_reaches_the_players_it_names() {
    let mut h = two_players();
    h.handle(Inbound::Realm(RealmAnswer::Deliver {
        to: Deliver::AllExcept(ONE),
        text: "msg 5 shout".into(),
    }));
    assert!(h.take(1).is_empty(), "the shouter is left out");
    assert_eq!(h.take(2), ["msg 5 shout"]);
    h.handle(Inbound::Realm(RealmAnswer::Deliver {
        to: Deliver::Characters([ONE, CharacterId::new(99)].into()),
        text: "whisper".into(),
    }));
    assert_eq!(h.take(1), ["whisper"], "a character not on the shard is skipped");
    assert!(h.take(2).is_empty());
    h.handle(Inbound::Realm(RealmAnswer::Deliver {
        to: Deliver::All,
        text: "all".into(),
    }));
    assert_eq!((h.take(1), h.take(2)), (vec!["all".to_owned()], vec!["all".to_owned()]));
}

#[test]
fn a_joint_save_holds_both_answers_until_it_is_stored() {
    let mut h = two_players();
    h.send(1, &["joint 2"]);
    let outbound = h.take_outbound();
    let [Outbound::SaveJoint { saves, .. }] = outbound.as_slice() else {
        panic!("one joint save: {outbound:?}");
    };
    let parts: Vec<(CharacterId, u64)> = saves.iter().map(|p| (p.character, p.version)).collect();
    assert_eq!(parts, [(ONE, 4), (TWO, 4)]);
    assert!(h.take(1).is_empty() && h.take(2).is_empty(), "both answers are held");
    // The host answers both parts of a stored joint save.
    stored(&mut h, 1, 4);
    stored(&mut h, 2, 4);
    assert_eq!(h.take(1), ["joint given"]);
    assert_eq!(h.take(2), ["joint taken"]);
}

#[test]
fn a_reserved_operation_is_saved_with_its_rows_and_answered_once_stored() {
    let mut h = two_players();
    h.send(1, &["reserve 9"]);
    let op = RealmOp::Probe {
        key: 9,
        write: RealmWrite::None,
    };
    assert_eq!(
        h.take_realm(),
        [RealmRequest::Reserve {
            character: ONE,
            op: op.clone()
        }]
    );
    h.handle(Inbound::Realm(RealmAnswer::Reserved {
        character: ONE,
        op_id: RealmOpId(3),
        op,
    }));
    let outbound = h.take_outbound();
    let [Outbound::SaveWith { save, realm, op_id }] = outbound.as_slice() else {
        panic!("one save with realm rows: {outbound:?}");
    };
    assert_eq!(
        (save.character, save.version, realm, *op_id),
        (ONE, 4, &RealmWrite::None, RealmOpId(3))
    );
    assert!(h.take(1).is_empty(), "held until stored");
    stored(&mut h, 1, 4);
    assert_eq!(h.take(1), ["reserved 3"]);
}

#[test]
fn a_refused_operation_is_answered_at_once_and_an_answer_for_a_departed_character_is_dropped() {
    let mut h = two_players();
    h.handle(Inbound::Realm(RealmAnswer::Refused {
        character: TWO,
        kind: RealmAnswerKind::Probe,
        why: Refusal::Taken,
    }));
    assert_eq!(h.take(2), ["refused Taken"]);
    h.exit(2);
    h.take(1);
    h.take_outbound();
    h.handle(Inbound::Realm(RealmAnswer::Refused {
        character: TWO,
        kind: RealmAnswerKind::Probe,
        why: Refusal::Busy,
    }));
    assert!(h.take(2).is_empty() && h.take(1).is_empty());
    assert!(h.take_outbound().is_empty());
}

/// Review R1-1: an operation reserved and not saved while its answer is handled is told abandoned to the realm, so its
/// reservation is released: its character left, its handler faulted, or the shard stopped.
#[test]
fn a_reserved_operation_never_saved_is_abandoned() {
    let reserved = |key, op_id| {
        Inbound::Realm(RealmAnswer::Reserved {
            character: ONE,
            op_id: RealmOpId(op_id),
            op: RealmOp::Probe {
                key,
                write: RealmWrite::None,
            },
        })
    };
    let abandoned = |outbound: &[Outbound], op_id| {
        outbound
            .iter()
            .any(|out| matches!(out, Outbound::Abandoned { op_id: id } if *id == RealmOpId(op_id)))
    };
    // The handler faults before it saves.
    let mut h = two_players();
    h.handle(reserved(666, 4));
    let outbound = h.take_outbound();
    assert!(abandoned(&outbound, 4), "{outbound:?}");
    assert!(!outbound.iter().any(|out| matches!(out, Outbound::SaveWith { .. })));
    // Saved: not abandoned.
    h.handle(reserved(9, 5));
    let outbound = h.take_outbound();
    assert!(!abandoned(&outbound, 5), "{outbound:?}");
    // The character left before the answer came.
    let mut h = two_players();
    h.exit(1);
    h.take_outbound();
    h.handle(reserved(9, 6));
    assert_eq!(h.take_outbound(), [Outbound::Abandoned { op_id: RealmOpId(6) }]);
    // The shard stopped.
    h.handle(Inbound::Shutdown);
    h.take_outbound();
    h.handle(reserved(9, 7));
    assert_eq!(h.take_outbound(), [Outbound::Abandoned { op_id: RealmOpId(7) }]);
}
