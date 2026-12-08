//! Companions (`packets::companions`): the server's lines as the reference server's mate packet classes write them,
//! and the client's orders as it reads them (`docs/spec/companions/entities.md` §4).

use packets::chat::ChatText;
use packets::companions::{
    ClearMates, Control, DialogRun, MateGauges, MateOrder, MateOrders, MateSay, MateSlots, MateWindowRequest,
    MoveMates, PartnerCardIn, PartnerCardMark, PartnerGear, PartnerSkillMark, PartnerSkillMarks, PartnerWindow,
    PartyList, PartyMate, PetWindow, PstBuff, PstBuffs, RANK_S_MARKERS, Three, Zeros, mate_in,
};
use packets::groups::{PartyEntries, PartyEntry};
use packets::monsters::{NpcIn, NpcTag};
use proto::Nullable;

use crate::support::{channel_packet, wire};

fn line<'a, P: proto::Packet<'a>>(packet: &P) -> String {
    let mut out = String::new();
    proto::encode_into(packet, &mut out);
    out
}

/// A pet's `in 2` (reference server: the NPC packet with owner 3, `NoEffect` 1, morph −1, its type + 1 = 2) and a
/// partner's (type + 1 = 1, a skin as its form).
#[test]
fn a_mate_is_an_npc_in_with_its_owner() {
    wire!(
        mate_in(333, 7, (10, 11), 2, (100, 50), 42, false, -1, "@", 1),
        "in 2 333 7 10 11 2 100 50 0 0 3 42 1 0 -1 @ 2 -1 0 0 0 0 0 0 0 0 0 0 0",
        NpcIn<'_>
    );
    wire!(
        mate_in(317, 8, (9, 11), 4, (1, 0), 42, true, 2105, "Berry", 0),
        "in 2 317 8 9 11 4 1 0 0 0 3 42 1 1 2105 Berry 1 -1 0 0 0 0 0 0 0 0 0 0 0",
        NpcIn<'_>
    );
}

/// A partner transformed by its card (reference server: the partner-with-card `in`, 25 fields).
#[test]
fn a_partner_with_its_card() {
    wire!(
        PartnerCardIn {
            kind: NpcTag,
            vnum: 317,
            id: 8,
            x: 9,
            y: 11,
            direction: 2,
            hp_percent: 100,
            mp_percent: 100,
            unknown_8: 0,
            faction: 0,
            owner_kind: 3,
            owner: 42,
            unknown_12: 1,
            sitting: false,
            morph: 2309,
            name: "Ragnar",
            unknown_16: 1,
            unknown_17: 0,
            unknown_18: 1,
            skills: Three([1236, 0, 1238]),
            rank_s: Three([RANK_S_MARKERS[0], 0, 0]),
            unknown_23: 0,
            unknown_24: 0,
        },
        "in 2 317 8 9 11 2 100 100 0 0 3 42 1 0 2309 Ragnar 1 0 1 1236 0 1238 4237 0 0 0 0",
        PartnerCardIn<'_>
    );
}

#[test]
fn control_and_the_party_list() {
    wire!(Control::of(7), "ctl 2 7 3 0", Control);
    // pst: three zeros, then each buff followed by a space; none leaves the space before the field.
    let gauges = |buffs| MateGauges {
        kind: NpcTag,
        id: 7,
        mate_kind: 1,
        hp_percent: 100,
        mp_percent: 50,
        hp: 300,
        mp: 25,
        unknown_7: 0,
        unknown_8: 0,
        unknown_9: 0,
        buffs: PstBuffs(buffs),
    };
    assert_eq!(line(&gauges(&[])), "pst 2 7 1 100 50 300 25 0 0 0 ");
    let buffs = [PstBuff { card: 136, level: 1 }, PstBuff { card: 4002, level: 99 }];
    assert_eq!(line(&gauges(&buffs)), "pst 2 7 1 100 50 300 25 0 0 0 136.1 4002.99 ");

    let entries = [
        PartyEntry::Mate(PartyMate::new(8, 0, 42, "Berry", 317)),
        PartyEntry::Mate(PartyMate::new(7, 1, 5, "Pet^Cat", 333)),
    ];
    assert_eq!(
        line(&PartyList {
            count: 2,
            entries: Some(PartyEntries(entries[..].into())),
        }),
        "pinit 2 2|8|0|42|Berry|-1|317|1|0|1|0 2|7|1|5|Pet^Cat|-1|333|1|0|1|0"
    );
    assert_eq!(
        line(&PartyList {
            count: 0,
            entries: None
        }),
        "pinit 0"
    );
}

/// The windows: `p_clear`, `sc_p_stc` of a new character (10 pets, 3 partners: `0 0`), a pet's 40 fields, a partner's
/// with and without gear and card.
#[test]
fn the_mate_windows() {
    wire!(ClearMates, "p_clear", ClearMates);
    wire!(MateSlots::of(10, 3), "sc_p_stc 0 0", MateSlots);
    wire!(MateSlots::of(90, 12), "sc_p_stc 8 9", MateSlots);
    wire!(
        PetWindow {
            slot: 0,
            vnum: 333,
            id: 7,
            level: 5,
            loyalty: 1000,
            xp: 12,
            attack_kind: 0,
            attack_upgrade: 0,
            damage_min: 20,
            damage_max: 30,
            hit_rate: 40,
            crit_chance: 4,
            crit_damage: 70,
            defence_upgrade: 0,
            melee_defence: 11,
            melee_dodge: 12,
            ranged_defence: 13,
            ranged_dodge: 14,
            magic_defence: 15,
            element: 0,
            fire: 1,
            water: 2,
            light: 3,
            dark: 4,
            hp: 300,
            hp_max: 310,
            mp: 25,
            mp_max: 50,
            in_team: true,
            level_xp: 900,
            can_pick_up: false,
            name: "Cat",
            summonable: false,
            unknown: Zeros,
        },
        "sc_p 0 333 7 5 1000 12 0 0 20 30 40 4 70 0 11 12 13 14 15 0 1 2 3 4 300 310 25 50 1 900 0 Cat 0 0 0 0 0 0 0 0",
        PetWindow<'_>
    );
    let partner = |gear: Option<PartnerGear>, card, skills| PartnerWindow {
        slot: 1,
        vnum: 317,
        id: 0,
        level: 42,
        loyalty: 1000,
        xp: 77,
        weapon: Nullable(gear),
        armor: Nullable(gear),
        gloves: Nullable(None),
        boots: Nullable(None),
        unknown_10: 0,
        unknown_11: 0,
        attack_kind: 1,
        attack_upgrade: 7,
        damage_min: 1,
        damage_max: 2,
        hit_rate: 3,
        crit_chance: 4,
        crit_damage: 5,
        defence_upgrade: 6,
        melee_defence: 7,
        melee_dodge: 8,
        ranged_defence: 9,
        ranged_dodge: 10,
        magic_defence: 11,
        element: 2,
        fire: 12,
        water: 13,
        light: 14,
        dark: 15,
        hp: 900,
        hp_max: 1000,
        mp: 80,
        mp_max: 90,
        in_team: false,
        level_xp: 5000,
        name: "Berry",
        morph: -1,
        summonable: true,
        card,
        skills,
        unknown_25: 0,
        unknown_26: 0,
        card_upgrade: 0,
    };
    wire!(
        partner(None, Nullable(None), PartnerSkillMarks(None)),
        "sc_n 1 317 0 42 1000 77 -1 -1 -1 -1 0 0 1 7 1 2 3 4 5 6 7 8 9 10 11 2 12 13 14 15 900 1000 80 90 0 5000 Berry -1 1 \
         -1 -1 -1 -1 0 0 0",
        PartnerWindow<'_>
    );
    let gear = PartnerGear {
        vnum: 990,
        rarity: 7,
        upgrade: 10,
    };
    let skills = [
        PartnerSkillMark { skill: 1236, rank: 7 },
        PartnerSkillMark::default(),
        PartnerSkillMark { skill: 1238, rank: 1 },
    ];
    wire!(
        partner(
            Some(gear),
            Nullable(Some(PartnerCardMark {
                vnum: 4825,
                agility: 100
            })),
            PartnerSkillMarks(Some(skills))
        ),
        "sc_n 1 317 0 42 1000 77 990.7.10 990.7.10 -1 -1 0 0 1 7 1 2 3 4 5 6 7 8 9 10 11 2 12 13 14 15 900 1000 80 90 0 \
         5000 Berry -1 1 4825.100 1236.7 0.0 1238.1 0 0 0",
        PartnerWindow<'_>
    );
}

/// The client's orders: `ptctl` (map, count, triples to the end of the line), `say_p`, `n_run 4`, `npinfo`.
#[test]
fn the_clients_orders() {
    let moves: MoveMates = channel_packet("ptctl 1 2 8 9 11 7 11 12").unwrap();
    assert_eq!((moves.map, moves.count), (1, 2));
    assert_eq!(
        moves.orders.iter().collect::<Vec<_>>(),
        [MateOrder { id: 8, x: 9, y: 11 }, MateOrder { id: 7, x: 11, y: 12 }]
    );
    assert_eq!(
        MateOrders::new(&[MateOrder { id: 1, x: 2, y: 3 }; MateOrders::CAPACITY + 1]),
        None
    );
    assert!(channel_packet::<MoveMates>("ptctl 1 5 1 2 3 1 2 3 1 2 3 1 2 3 1 2 3").is_err());
    assert!(channel_packet::<MoveMates>("ptctl 1 1 8 9").is_err());

    let said: MateSay<'_> = channel_packet("say_p 7 hello^there").unwrap();
    assert_eq!((said.id, said.message), (7, ChatText::new("hello there")));

    let run: DialogRun = channel_packet("n_run 4 6 3 7").unwrap();
    assert_eq!(
        (run.run, run.action, run.entity_kind, run.id),
        (DialogRun::MATE, 6, Some(3), Some(7))
    );
    let bare: DialogRun = channel_packet("n_run 4 7").unwrap();
    assert_eq!((bare.entity_kind, bare.id), (None, None));

    let window: MateWindowRequest = channel_packet("npinfo 0").unwrap();
    assert_eq!(window.page, Some(0));
}

/// `suctl`: cast ID, an unknown number, the mate's ID, the target's kind and ID (reference server's packet).
#[test]
fn the_attack_order() {
    let order: packets::companions::MateAttack = channel_packet("suctl 0 1 3 3 9").unwrap();
    assert_eq!(order.mate, 3);
    assert_eq!(order.target, packets::entity::EntityRef::monster(9));
    assert!(channel_packet::<packets::companions::MateAttack>("suctl 0 1 3").is_err());
}
