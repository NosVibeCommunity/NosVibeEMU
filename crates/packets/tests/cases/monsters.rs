//! Monsters and NPCs on a map (`docs/spec/monsters/entities.md` §6): `in 3`, `in 2`, `st`, `ncif`, and the entity
//! references of `out` and `mv`, against the reference server's layouts, and round trips with random values.

use packets::entity::{EntityKind, EntityRef};
use packets::monsters::{EntityEffect, EntityState, MonsterIn, NpcIn, SelectEntity, TargetBuffs};
use packets::movement::Moved;
use packets::world::EntityOut;

use crate::support::{Rng, round_trip, wire};

#[test]
fn the_server_lines() {
    // A monster of the map join: no appearing effect (field 12 is `1`), its packet's defaults around.
    wire!(
        MonsterIn::new(333, 17, 15, 8, 2, 100, 100, true),
        "in 3 333 17 15 8 2 100 100 0 0 0 -1 1 0 0 - 0 -1 0 0 0 0 0 0 0 0",
        MonsterIn<'_>
    );
    // An NPC with a dialog, as a respawn shows it (with the effect).
    wire!(
        NpcIn::new(2, 4, 16, 1, 0, 100, 100, 7, false),
        "in 2 2 4 16 1 0 100 100 7 0 0 -1 0 0 -1 @ 0 -1 0 0 0 0 0 0 0 0 0 0 0",
        NpcIn<'_>
    );
    let state = EntityState {
        entity: EntityRef::monster(17),
        level: 12,
        hero_level: 0,
        hp_percent: 50,
        mp_percent: 100,
        hp: 145,
        mp: 60,
        max_hp: 290,
        max_mp: 60,
        icon: 0,
        buffs: None,
    };
    // Without buffs the line ends after the icon (the client reads buffs from index 11).
    wire!(state, "st 3 17 12 0 50 100 145 60 290 60 0", EntityState);
    let buffed = EntityState {
        buffs: TargetBuffs::new(&[(123, 5), (456, 10)]),
        ..state
    };
    wire!(buffed, "st 3 17 12 0 50 100 145 60 290 60 0 123.5 456.10", EntityState);
    wire!(
        EntityOut {
            entity: EntityRef::monster(17)
        },
        "out 3 17",
        EntityOut
    );
    wire!(
        Moved {
            entity: EntityRef::npc(4),
            x: 17,
            y: 1,
            speed: 6
        },
        "mv 2 4 17 1 6",
        Moved
    );
    // A monster noticed the player (the reference server's "targeted" effect).
    wire!(
        EntityEffect {
            entity: EntityRef::monster(17),
            effect: EntityEffect::NOTICED
        },
        "eff 3 17 5000",
        EntityEffect
    );
}

#[test]
fn the_client_lines() {
    let selected: SelectEntity = proto::decode_line("ncif 3 17").unwrap();
    assert_eq!(selected.entity, EntityRef::monster(17));
    assert_eq!(selected.entity.client_id(), Some(17));
    let player: SelectEntity = proto::decode_line("ncif 1 42").unwrap();
    assert_eq!(player.entity.kind(), EntityKind::Player);
    assert_eq!(player.entity.client_id(), None, "a player is named by its character");
    let beyond: SelectEntity = proto::decode_line("ncif 3 4294967296").unwrap();
    assert_eq!(beyond.entity.client_id(), None, "beyond any client ID of an instance");
}

#[test]
fn another_kind_of_in_does_not_read_as_a_monster_or_an_npc() {
    let npc = "in 2 2 4 16 1 0 100 100 7 0 0 -1 0 0 -1 @ 0 -1 0 0 0 0 0 0 0 0 0 0 0";
    assert!(proto::decode_line::<MonsterIn<'_>>(npc).is_err());
    let monster = "in 3 333 17 15 8 2 100 100 0 0 0 -1 1 0 0 - 0 -1 0 0 0 0 0 0 0 0";
    assert!(proto::decode_line::<NpcIn<'_>>(monster).is_err());
    assert!(proto::decode_line::<EntityState>("st 3 17 12 0 50 100 145 60 290 60 0 123").is_err());
}

#[test]
fn every_monster_packet_survives_a_round_trip() {
    let mut rng = Rng::new(52);
    let u8 = |rng: &mut Rng| rng.next() as u8;
    let u16 = |rng: &mut Rng| rng.next() as u16;
    let u32 = |rng: &mut Rng| rng.next() as u32;
    for _ in 0..200 {
        let flag = rng.next().is_multiple_of(2);
        round_trip!(
            MonsterIn::new(
                u32(&mut rng),
                u32(&mut rng),
                u16(&mut rng),
                u16(&mut rng),
                u8(&mut rng),
                u8(&mut rng),
                u8(&mut rng),
                flag
            ),
            MonsterIn<'_>
        );
        round_trip!(
            NpcIn::new(
                u32(&mut rng),
                u32(&mut rng),
                u16(&mut rng),
                u16(&mut rng),
                u8(&mut rng),
                u8(&mut rng),
                u8(&mut rng),
                u32(&mut rng),
                flag
            ),
            NpcIn<'_>
        );
        round_trip!(
            EntityEffect {
                entity: EntityRef::monster(u32(&mut rng)),
                effect: u32(&mut rng)
            },
            EntityEffect
        );
        let buffs: Vec<(u16, u8)> = (0..rng.below(TargetBuffs::CAPACITY + 1))
            .map(|_| (u16(&mut rng), u8(&mut rng)))
            .collect();
        round_trip!(
            EntityState {
                entity: EntityRef::npc(u32(&mut rng)),
                level: u8(&mut rng),
                hero_level: u8(&mut rng),
                hp_percent: u8(&mut rng),
                mp_percent: u8(&mut rng),
                hp: u32(&mut rng),
                mp: u32(&mut rng),
                max_hp: u32(&mut rng),
                max_mp: u32(&mut rng),
                icon: rng.next() as i16,
                buffs: if buffs.is_empty() {
                    None
                } else {
                    TargetBuffs::new(&buffs)
                },
            },
            EntityState
        );
        round_trip!(
            SelectEntity {
                entity: EntityRef::monster(u32(&mut rng))
            },
            SelectEntity
        );
    }
}
