//! Moving (`packets::movement`): the server's lines as the reference server's packet classes write them, and the
//! client's lines as the client's send templates write them and the reference server reads them.

use ids::CharacterId;
use packets::entity::{EntityKind, EntityRef};
use packets::movement::{Condition, Moved, Rest, RestEntities, RestState, TakePortal, Teleported, Turn, Turned, Walk};
use proto::DecodeErrorKind;

use crate::support::{channel_packet, wire};

const ALICE: CharacterId = CharacterId::new(42);

fn alice() -> EntityRef {
    EntityRef::player(ALICE)
}

#[test]
fn the_server_lines() {
    wire!(
        Moved {
            entity: alice(),
            x: 80,
            y: 117,
            speed: 11
        },
        "mv 1 42 80 117 11",
        Moved
    );
    wire!(
        Teleported {
            entity: alice(),
            x: 79,
            y: 116,
            unknown_4: 0
        },
        "tp 1 42 79 116 0",
        Teleported
    );
    wire!(
        Condition {
            entity: alice(),
            cannot_attack: false,
            cannot_move: false,
            speed: 11
        },
        "cond 1 42 0 0 11",
        Condition
    );
    wire!(
        Condition {
            entity: alice(),
            cannot_attack: true,
            cannot_move: true,
            speed: 0
        },
        "cond 1 42 1 1 0",
        Condition
    );
    wire!(
        RestState {
            entity: alice(),
            sitting: true
        },
        "rest 1 42 1",
        RestState
    );
    wire!(
        Turned {
            entity: alice(),
            direction: 6
        },
        "dir 1 42 6",
        Turned
    );
}

#[test]
fn a_walk_as_the_client_sends_it() {
    // `walk {int} {int} {int} {int}`; the reference server reads x 80, y 117, the check 1 and the speed 11.
    assert_eq!(
        channel_packet::<Walk>("walk 80 117 1 11"),
        Ok(Walk {
            x: 80,
            y: 117,
            check: 1,
            speed: 11
        })
    );
    // A coordinate the grid cannot have is a decode error, not a wrapped number.
    assert_eq!(
        channel_packet::<Walk>("walk -1 117 1 11"),
        Err((DecodeErrorKind::InvalidNumber, "Walk.x"))
    );
    assert_eq!(
        channel_packet::<Walk>("walk 80 117 1"),
        Err((DecodeErrorKind::UnexpectedEnd, "Walk.speed"))
    );
}

#[test]
fn the_walk_check_is_the_clients() {
    // The client: `((x + y) mod 3) == 1`, as a 0 or 1.
    for (x, y, check) in [
        (0, 0, 0),
        (1, 0, 1),
        (0, 1, 1),
        (2, 0, 0),
        (2, 2, 1),
        (80, 117, 0),
        (3, 4, 1),
        (65_535, 65_535, 0),
        (65_535, 65_534, 0),
        (65_534, 65_534, 1),
    ] {
        assert_eq!(Walk::check_of(x, y), check, "({x}, {y})");
        let walk = Walk { x, y, check, speed: 11 };
        assert!(walk.has_valid_check());
        assert!(
            !Walk {
                check: 1 - check,
                ..walk
            }
            .has_valid_check()
        );
    }
}

#[test]
fn rest_reads_pairs_to_the_end_of_the_line() {
    let one = channel_packet::<Rest>("rest 1 1 42").unwrap();
    assert_eq!(one.count, 1);
    assert_eq!(one.entities.iter().collect::<Vec<_>>(), [alice()]);

    // The count is not trusted: the reference server reads the pairs whatever it says.
    let zero = channel_packet::<Rest>("rest 0 1 42").unwrap();
    assert_eq!(zero.entities.len(), 1);

    let mate = channel_packet::<Rest>("rest 2 1 42 2 1000005").unwrap();
    let kinds: Vec<_> = mate.entities.iter().map(EntityRef::kind).collect();
    assert_eq!(kinds, [EntityKind::Player, EntityKind::Npc]);
    assert_eq!(mate.entities.iter().nth(1).map(EntityRef::raw_id), Some(1_000_005));
    assert_eq!(mate.entities.iter().nth(1).and_then(EntityRef::as_player), None);

    let three = channel_packet::<Rest>("rest 3 1 42 2 7 2 8").unwrap();
    assert_eq!(three.entities.len(), RestEntities::CAPACITY);

    let none = channel_packet::<Rest>("rest 0").unwrap();
    assert!(none.entities.is_empty());
}

#[test]
fn rest_refuses_a_broken_pair_and_more_than_three() {
    assert_eq!(
        channel_packet::<Rest>("rest 1 1"),
        Err((DecodeErrorKind::UnexpectedEnd, "Rest.entities"))
    );
    assert_eq!(
        channel_packet::<Rest>("rest 1 5 42"),
        Err((DecodeErrorKind::InvalidValue, "Rest.entities"))
    );
    assert_eq!(
        channel_packet::<Rest>("rest 4 1 42 2 7 2 8 2 9"),
        Err((DecodeErrorKind::TrailingElements, "Rest.entities"))
    );
}

#[test]
fn rest_entities_are_built_up_to_the_capacity() {
    let four = [alice(); 4];
    assert_eq!(RestEntities::new(&four), None);
    let built = RestEntities::new(&four[..2]).unwrap();
    assert_eq!(built.len(), 2);
    let mut line = String::new();
    proto::encode_into(
        &Rest {
            count: 2,
            entities: built,
        },
        &mut line,
    );
    assert_eq!(line, "rest 2 1 42 1 42");
}

#[test]
fn dir_as_the_client_sends_it() {
    // `dir {int} {int} {long}`: the direction first, then the entity.
    assert_eq!(
        channel_packet::<Turn>("dir 2 1 42"),
        Ok(Turn {
            direction: 2,
            entity: alice()
        })
    );
}

#[test]
fn preq_bare_and_confirmed() {
    assert_eq!(channel_packet::<TakePortal>("preq"), Ok(TakePortal { confirmed: None }));
    // A dialog's answer, `#preq^1`, once its `#` is set aside: `^` separates like a space.
    assert_eq!(
        channel_packet::<TakePortal>("preq^1"),
        Ok(TakePortal { confirmed: Some(true) })
    );
    assert_eq!(
        channel_packet::<TakePortal>("preq 0"),
        Ok(TakePortal { confirmed: Some(false) })
    );
    assert_eq!(
        channel_packet::<TakePortal>("preq 2"),
        Err((DecodeErrorKind::InvalidValue, "TakePortal.confirmed"))
    );
}

#[test]
fn an_entity_of_an_unknown_kind_is_refused() {
    for line in ["mv 0 42 1 1 1", "mv 4 42 1 1 1", "mv -1 42 1 1 1", "mv 1 -1 1 1 1"] {
        assert!(proto::decode_line::<Moved>(line).is_err(), "{line:?}");
    }
    for (kind, expected) in [
        ("1", EntityKind::Player),
        ("2", EntityKind::Npc),
        ("3", EntityKind::Monster),
        ("9", EntityKind::Object),
    ] {
        let line = format!("out {kind} 7");
        let out = proto::decode_line::<packets::world::EntityOut>(&line).unwrap();
        assert_eq!(out.entity.kind(), expected);
        assert_eq!(out.entity.raw_id(), 7);
        assert_eq!(out.entity.as_player().is_some(), expected == EntityKind::Player);
    }
}
