//! Skills, hits, death and revival (`docs/spec/combat/skills.md`, `hits.md`, `death.md`): the exact lines of the
//! reference server's layouts, what the client sends, and round trips with random values.

use std::borrow::Cow;

use packets::combat::{
    Cancel, CastOnCell, CastStart, Died, Pushed, QUICK_CELLS, QuickBar, QuickCell, QuickCells, QuickSet, QuickSetCell,
    QuickSetKind, QuickSlot, Revival, Revive, SkillEntries, SkillHit, SkillList, SkillOnCell, SkillReady, Status,
    StatusBuff, StatusBuffs, TargetInfo, UseAreaSkill, UseSkill,
};
use packets::entity::EntityRef;

use crate::support::{Rng, round_trip, wire};

fn player(id: u64) -> EntityRef {
    EntityRef::player(ids::CharacterId::new(id))
}

#[test]
fn the_server_lines() {
    // An adventurer's base skills, a tattoo at level 9, its learned skills.
    wire!(
        SkillList {
            unknown: 0,
            base: 200,
            base_2: 201,
            entries: Some(SkillEntries {
                tattoos: Cow::Borrowed(&[(700, 9)]),
                skills: Cow::Borrowed(&[200, 201, 209]),
            }),
        },
        "ski 0 200 201 700|9 200 201 209",
        SkillList<'_>
    );
    wire!(
        SkillList {
            unknown: 0,
            base: 220,
            base_2: 221,
            entries: None,
        },
        "ski 0 220 221",
        SkillList<'_>
    );
    let mut cells = QuickCells::default();
    cells.0[0] = QuickCell {
        kind: 1,
        group: 1,
        value: 0,
    };
    let empty = " 0.-1.-1".repeat(QUICK_CELLS - 1);
    wire!(QuickBar { bar: 1, cells }, &format!("qslot 1 1.1.0{empty}"), QuickBar);
    wire!(
        QuickSlot {
            bar: 0,
            slot: 3,
            cell: QuickSetCell {
                kind: 0,
                group: -1,
                value: -1,
                unknown: 0
            }
        },
        "qset 0 3 0.-1.-1.0",
        QuickSlot
    );
    wire!(
        CastStart::new(player(42), EntityRef::monster(17), 220, 0, 4006),
        "ct 1 42 3 17 -1 4006 220",
        CastStart
    );
    wire!(
        Pushed::new(EntityRef::monster(17), 12, 4, 8),
        "guri 3 3 17 12 4 3 8 2 -1 0",
        Pushed
    );
    // A skill on a cell: its cast (stored values as they are), then where it lands.
    wire!(
        CastOnCell::new(player(42), 233, 0, 4400),
        "ct_n 1 42 3 -1 0 4400 233",
        CastOnCell
    );
    wire!(
        SkillOnCell {
            caster: player(42),
            x: 31,
            y: 58,
            skill: 233,
            cooldown: 40,
            animation: 12,
            effect: 4401,
            unknown_8: 0,
            unknown_9: 0,
            unknown_10: 1,
        },
        "bs 1 42 31 58 233 40 12 4401 0 0 1",
        SkillOnCell
    );
    wire!(
        SkillHit {
            caster: player(42),
            target: EntityRef::monster(17),
            skill: 220,
            cooldown: 6,
            animation: 10,
            effect: 4007,
            unknown_8: 0,
            unknown_9: 0,
            alive: true,
            hp_percent: 66,
            damage: 120,
            mode: 3,
            reflection: false,
            hp: Some(240),
            hp_max: Some(360),
        },
        "su 1 42 3 17 220 6 10 4007 0 0 1 66 120 3 0 240 360",
        SkillHit
    );
    // A success without damage (a skill on its caster): mode -1.
    wire!(
        SkillHit {
            caster: player(42),
            target: player(42),
            skill: 238,
            cooldown: 300,
            animation: 0,
            effect: 0,
            unknown_8: 0,
            unknown_9: 0,
            alive: true,
            hp_percent: 100,
            damage: 0,
            mode: -1,
            reflection: false,
            hp: Some(360),
            hp_max: Some(360),
        },
        "su 1 42 1 42 238 300 0 0 0 0 1 100 0 -1 0 360 360",
        SkillHit
    );
    wire!(SkillReady { cast_id: 6 }, "sr 6", SkillReady);
    wire!(Cancel::SKILL, "cancel 0 0 1", Cancel);
    wire!(
        Died {
            entity: EntityRef::monster(17),
            killer: player(42)
        },
        "die 3 17 1 42",
        Died
    );
    wire!(
        Revive {
            entity: player(42),
            lives: 0
        },
        "revive 1 42 0",
        Revive
    );
    wire!(
        Status {
            entity: EntityRef::monster(17),
            level: 12,
            hero_level: 0,
            hp_percent: 50,
            mp_percent: 100,
            hp: 120,
            mp: 40,
            hp_max: 240,
            mp_max: 40,
            unknown_10: 0,
            buffs: None,
        },
        "st 3 17 12 0 50 100 120 40 240 40 0",
        Status<'_>
    );
    wire!(
        Status {
            entity: player(42),
            level: 30,
            hero_level: 2,
            hp_percent: 100,
            mp_percent: 90,
            hp: 900,
            mp: 450,
            hp_max: 900,
            mp_max: 500,
            unknown_10: 0,
            buffs: Some(StatusBuffs(Cow::Borrowed(&[
                StatusBuff { card: 7, level: 30 },
                StatusBuff { card: 21, level: 1 }
            ]))),
        },
        "st 1 42 30 2 100 90 900 450 900 500 0 7.30 21.1",
        Status<'_>
    );
}

#[test]
fn the_client_lines() {
    let used: UseSkill = proto::decode_line("u_s 1 3 17").unwrap();
    assert_eq!((used.cast_id, used.target, used.x), (1, EntityRef::monster(17), None));
    let dash: UseSkill = proto::decode_line("u_s 5 3 17 12 8").unwrap();
    assert_eq!((dash.x, dash.y), (Some(12), Some(8)));
    let area: UseAreaSkill = proto::decode_line("u_as 9 30 41").unwrap();
    assert_eq!((area.cast_id, area.x, area.y), (9, 30, 41));
    let set: QuickSet = proto::decode_line("qset 1 0 4 1 2").unwrap();
    assert_eq!(
        set,
        QuickSet {
            kind: QuickSetKind::Skill,
            bar: 0,
            slot: 4,
            group: Some(1),
            value: Some(2)
        }
    );
    let removed: QuickSet = proto::decode_line("qset 3 1 7").unwrap();
    assert_eq!((removed.kind, removed.group), (QuickSetKind::Remove, None));
    let selected: TargetInfo = proto::decode_line("ncif 3 17").unwrap();
    assert_eq!(selected.target, EntityRef::monster(17));
    let revival: Revival = proto::decode_line("revival 1").unwrap();
    assert_eq!(revival.kind, 1);
    assert!(proto::decode_line::<QuickSet>("qset 4 0 0").is_err(), "no such request");
}

#[test]
fn every_combat_packet_survives_a_round_trip() {
    let mut rng = Rng::new(56);
    let u16 = |rng: &mut Rng| rng.next() as u16;
    let i16 = |rng: &mut Rng| rng.next() as i16;
    let u32 = |rng: &mut Rng| rng.next() as u32;
    for _ in 0..200 {
        let flag = rng.next().is_multiple_of(2);
        let tattoos: Vec<(u16, u8)> = (0..rng.below(3)).map(|_| (u16(&mut rng), rng.next() as u8)).collect();
        let skills: Vec<u16> = (0..rng.below(20)).map(|_| u16(&mut rng)).collect();
        let entries = (!tattoos.is_empty() || !skills.is_empty()).then_some(SkillEntries {
            tattoos: Cow::Owned(tattoos),
            skills: Cow::Owned(skills),
        });
        round_trip!(
            SkillList {
                unknown: 0,
                base: u16(&mut rng),
                base_2: u16(&mut rng),
                entries,
            },
            SkillList<'_>
        );
        let mut cells = QuickCells::default();
        for cell in &mut cells.0 {
            *cell = QuickCell {
                kind: rng.next() as u8 % 2,
                group: i16(&mut rng),
                value: i16(&mut rng),
            };
        }
        round_trip!(
            QuickBar {
                bar: rng.next() as u8,
                cells
            },
            QuickBar
        );
        round_trip!(
            SkillHit {
                caster: player(rng.next()),
                target: EntityRef::monster(u32(&mut rng)),
                skill: rng.next() as i32,
                cooldown: u16(&mut rng),
                animation: rng.next() as i32,
                effect: rng.next() as i32,
                unknown_8: 0,
                unknown_9: 0,
                alive: flag,
                hp_percent: rng.next() as u8,
                damage: u32(&mut rng),
                mode: rng.next() as i8,
                reflection: !flag,
                hp: flag.then(|| u32(&mut rng)),
                hp_max: flag.then(|| u32(&mut rng)),
            },
            SkillHit
        );
        round_trip!(
            CastStart::new(
                player(rng.next()),
                EntityRef::monster(u32(&mut rng)),
                u16(&mut rng),
                rng.next() as i32,
                rng.next() as i32
            ),
            CastStart
        );
        round_trip!(
            UseSkill {
                cast_id: u16(&mut rng),
                target: EntityRef::monster(u32(&mut rng)),
                x: flag.then(|| u16(&mut rng)),
                y: flag.then(|| u16(&mut rng)),
            },
            UseSkill
        );
    }
}
