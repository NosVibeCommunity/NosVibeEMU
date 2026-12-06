//! Buffs (`docs/spec/combat/buffs.md` §4): the exact lines of the reference server's layouts and round trips.

use packets::buffs::{BuffCell, BuffEffectShown, BuffShown};
use packets::entity::EntityRef;

use crate::support::{Rng, round_trip, wire};

#[test]
fn the_server_lines() {
    let player = EntityRef::player(ids::CharacterId::new(7));
    // A buff of card 62 with 12.3 s left, cast at level 80; the same buff ending.
    wire!(
        BuffShown {
            entity: player,
            buff: BuffCell {
                charge: 0,
                card: 62,
                time: 123,
            },
            level: 80,
        },
        "bf 1 7 0.62.123 80",
        BuffShown
    );
    wire!(
        BuffShown {
            entity: EntityRef::monster(3),
            buff: BuffCell {
                charge: 0,
                card: 1,
                time: 0,
            },
            level: 1,
        },
        "bf 3 3 0.1.0 1",
        BuffShown
    );
    wire!(
        BuffEffectShown {
            entity: player,
            card: 4,
            time: 5000,
        },
        "bf_e 1 7 4 5000",
        BuffEffectShown
    );
}

#[test]
fn every_buff_packet_survives_a_round_trip() {
    let mut rng = Rng::new(57);
    for _ in 0..200 {
        let entity = EntityRef::monster(rng.next() as u32);
        round_trip!(
            BuffShown {
                entity,
                buff: BuffCell {
                    charge: rng.next() as u32,
                    card: rng.next() as u16,
                    time: rng.next(),
                },
                level: rng.next() as u8,
            },
            BuffShown
        );
        round_trip!(
            BuffEffectShown {
                entity,
                card: rng.next() as u16,
                time: rng.next(),
            },
            BuffEffectShown
        );
    }
}
