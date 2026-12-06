//! Experience, levels, drops and pickup (`docs/spec/rewards/`): the reference server's layouts and round trips.

use packets::entity::EntityRef;
use packets::rewards::{Gold, GroundDrop, GroundIn, Icon, LevelUp, PickUp, PickedUp};

use crate::support::{Rng, round_trip, wire};

fn player(id: u64) -> EntityRef {
    EntityRef::player(ids::CharacterId::new(id))
}

#[test]
fn the_server_lines() {
    wire!(LevelUp { character: 42 }, "levelup 42", LevelUp);
    wire!(Gold { gold: 1500, bank: 0 }, "gold 1500 0", Gold);
    wire!(
        GroundIn::new(1046, 7, 12, 9, 96),
        "in 9 1046 7 12 9 96 0 0 -1",
        GroundIn
    );
    wire!(
        GroundDrop {
            vnum: 2024,
            id: 8,
            x: 13,
            y: 9,
            amount: 3,
            quest: false,
            owner: 42,
        },
        "drop 2024 8 13 9 3 0 42",
        GroundDrop
    );
    wire!(
        GroundDrop {
            vnum: 2024,
            id: 8,
            x: 13,
            y: 9,
            amount: 1,
            quest: false,
            owner: -1,
        },
        "drop 2024 8 13 9 1 0 -1",
        GroundDrop
    );
    wire!(
        PickedUp {
            picker: player(42),
            id: 8,
            unknown_3: 0,
        },
        "get 1 42 8 0",
        PickedUp
    );
    wire!(
        Icon {
            entity: player(42),
            kind: Icon::ITEM,
            vnum: 2024,
        },
        "icon 1 42 1 2024",
        Icon
    );
}

#[test]
fn the_client_lines() {
    let get: PickUp = proto::decode_line("get 1 42 8").unwrap();
    assert_eq!(
        get,
        PickUp {
            picker: player(42),
            id: 8
        }
    );
    // Another kind's `in` is not a ground item's.
    assert!(proto::decode_line::<GroundIn>("in 3 1 2 15 8 2 100 100 0 0 0 -1 1 0 0 - 0 -1 0 0 0 0 0 0 0 0").is_err());
}

#[test]
fn round_trips() {
    let mut rng = Rng::new(58);
    for _ in 0..200 {
        let (vnum, id, amount) = (rng.next() as u32, rng.next() as u32, rng.next() as u32);
        let (x, y) = (rng.next() as u16, rng.next() as u16);
        round_trip!(GroundIn::new(vnum, id, x, y, amount), GroundIn);
        round_trip!(
            GroundDrop {
                vnum,
                id,
                x,
                y,
                amount,
                quest: rng.below(2) == 0,
                owner: i64::from(rng.next() as u32) - 1,
            },
            GroundDrop
        );
        round_trip!(
            Gold {
                gold: rng.next(),
                bank: rng.next()
            },
            Gold
        );
        round_trip!(
            PickUp {
                picker: player(rng.next() >> 1),
                id
            },
            PickUp
        );
    }
}
