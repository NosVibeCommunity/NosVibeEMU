//! The item packets (`docs/spec/items/packets.md`): exact lines in the reference server's layouts, what the client
//! sends, round trips with random values, and refused forms.

use std::borrow::Cow;

use ids::{CharacterId, ItemVnum, Pocket, SkillVnum};
use packets::chat::ChatText;
use packets::items::{
    AmuletInfo, ArmorInfo, CellonEntry, CellonList, CostumeHatInfo, CostumeSuitInfo, DestroyItem, FairyInfo,
    FashionInfo, ItemInfoRequest, JewelryInfo, MoveBetweenPockets, MoveItem, Numbers, PartnerCardInfo, PocketEntry,
    PocketList, PocketSizes, PocketSlot, RuneEntry, RuneList, ShellEntry, ShellInfo, ShellLines, ShellList, SkillList,
    SpecialistCardInfo, TakeOff, WeaponInfo, Wear,
};
use packets::ui::{Dialog, DialogAnswer, Question};
use packets::world::FairyLook;
use proto::{DecodeErrorKind, Nullable, decode_line};

use crate::support::{Rng, channel_packet, round_trip, wire};

fn vnum(n: u32) -> ItemVnum {
    ItemVnum::new(n)
}

#[test]
fn inv_of_each_pocket() {
    let empty = PocketList {
        pocket: Pocket::Equipment,
        items: Cow::Borrowed(&[]),
    };
    wire!(empty, "inv 0", PocketList<'_>);
    let gear = [
        PocketEntry::Gear {
            slot: 0,
            item: vnum(1),
            rarity: 7,
            upgrade: 13,
            extra: 0,
            runes: Some(2),
        },
        PocketEntry::Gear {
            slot: 5,
            item: vnum(901),
            rarity: -2,
            upgrade: 0,
            extra: 3,
            runes: None,
        },
    ];
    wire!(
        PocketList {
            pocket: Pocket::Equipment,
            items: Cow::Borrowed(&gear),
        },
        "inv 0 0.1.7.13.0.2 5.901.-2.0.3",
        PocketList<'_>
    );
    let etc = [
        PocketEntry::Stack {
            slot: 0,
            item: vnum(2024),
            amount: 10,
        },
        PocketEntry::Stack {
            slot: 1,
            item: vnum(2081),
            amount: 1,
        },
    ];
    wire!(
        PocketList {
            pocket: Pocket::Etc,
            items: Cow::Borrowed(&etc),
        },
        "inv 2 0.2024.10.0 1.2081.1.0",
        PocketList<'_>
    );
    let miniland = [PocketEntry::Miniland {
        slot: 3,
        item: vnum(3000),
        amount: 1,
    }];
    wire!(
        PocketList {
            pocket: Pocket::Miniland,
            items: Cow::Borrowed(&miniland),
        },
        "inv 3 3.3000.1",
        PocketList<'_>
    );
    let costume = [PocketEntry::Card {
        slot: 2,
        item: vnum(40),
        rarity: 0,
        upgrade: 0,
        extra: 0,
    }];
    wire!(
        PocketList {
            pocket: Pocket::Costume,
            items: Cow::Borrowed(&costume),
        },
        "inv 7 2.40.0.0.0",
        PocketList<'_>
    );
}

#[test]
fn ivn_puts_and_empties_a_slot() {
    wire!(
        PocketSlot {
            pocket: Pocket::Equipment,
            entry: PocketEntry::Gear {
                slot: 3,
                item: vnum(12),
                rarity: 0,
                upgrade: 5,
                extra: 0,
                runes: Some(0),
            },
        },
        "ivn 0 3.12.0.5.0.0",
        PocketSlot
    );
    wire!(
        PocketSlot {
            pocket: Pocket::Main,
            entry: PocketEntry::Stack {
                slot: 4,
                item: vnum(1002),
                amount: 15,
            },
        },
        "ivn 1 4.1002.15.0",
        PocketSlot
    );
    // The reference server's removal: item 0 (and amount 0) in every pocket's form.
    for pocket in [
        Pocket::Equipment,
        Pocket::Main,
        Pocket::Etc,
        Pocket::Specialist,
        Pocket::Costume,
    ] {
        let line = format!("ivn {} 7.0.0.0.0", pocket.code());
        let slot = PocketSlot {
            pocket,
            entry: PocketEntry::Empty { slot: 7 },
        };
        wire!(slot, &line, PocketSlot);
    }
}

#[test]
fn pocket_entries_refuse_other_forms() {
    for line in [
        "inv 1 0.1002.5",      // a stack without its closing 0
        "inv 1 0.1002.5.1",    // a closing number that is not 0
        "inv 0 0.1.7",         // gear without upgrade and extra
        "inv 0 0.1.7.0.0.0.0", // gear with an element too many
        "inv 4 0.1.0.0.0",     // no pocket 4
        "inv 6 0.900.0.0.0.0", // a card with an element too many
        "ivn 2 0.2024.-1.0",   // a negative amount
        "ivn 0 300.1.0.0.0.0", // a slot beyond a byte
    ] {
        let parsed = if line.starts_with("inv") {
            decode_line::<PocketList<'_>>(line).map(drop)
        } else {
            decode_line::<PocketSlot>(line).map(drop)
        };
        assert!(parsed.is_err(), "{line:?} was read");
    }
}

#[test]
fn exts_gives_the_base_sizes() {
    wire!(
        PocketSizes {
            unknown_0: 0,
            equipment: 48,
            main: 48,
            etc: 48,
            raid: 0,
        },
        "exts 0 48 48 48 0",
        PocketSizes
    );
}

#[test]
fn client_requests() {
    assert_eq!(
        channel_packet::<Wear>("wear 3 0"),
        Ok(Wear {
            slot: 3,
            pet: 0,
            bind: None
        })
    );
    // The bind question's answer, as the client sends it back.
    assert_eq!(
        channel_packet::<Wear>("wear^3^0^1"),
        Ok(Wear {
            slot: 3,
            pet: 0,
            bind: Some(true)
        })
    );
    assert_eq!(channel_packet::<TakeOff>("remove 1 0"), Ok(TakeOff { slot: 1, pet: 0 }));
    assert_eq!(
        channel_packet::<MoveItem>("mvi 1 0 5 3"),
        Ok(MoveItem {
            pocket: 1,
            slot: 0,
            amount: 5,
            to: 3
        })
    );
    assert_eq!(
        channel_packet::<MoveBetweenPockets>("mve 0 3 6 0"),
        Ok(MoveBetweenPockets {
            pocket: 0,
            slot: 3,
            to_pocket: 6,
            to: 0
        })
    );
    assert_eq!(
        channel_packet::<DestroyItem>("b_i 0 5"),
        Ok(DestroyItem {
            pocket: 0,
            slot: 5,
            step: None
        })
    );
    assert_eq!(
        channel_packet::<DestroyItem>("b_i^0^5^2"),
        Ok(DestroyItem {
            pocket: 0,
            slot: 5,
            step: Some(2)
        })
    );
    assert_eq!(
        channel_packet::<ItemInfoRequest>("eqinfo 1 3"),
        Ok(ItemInfoRequest {
            kind: 1,
            slot: 3,
            partner_slot: None,
            shop_owner: None
        })
    );
    assert_eq!(
        channel_packet::<Wear>("wear x 0"),
        Err((DecodeErrorKind::InvalidNumber, "Wear.slot"))
    );
    assert_eq!(
        channel_packet::<TakeOff>("remove 1"),
        Err((DecodeErrorKind::UnexpectedEnd, "TakeOff.pet"))
    );
}

#[test]
fn e_info_of_a_weapon_with_shell_and_runes() {
    let shells = [
        ShellEntry {
            rank: 4,
            option: 1,
            value: 180,
        },
        ShellEntry {
            rank: 4,
            option: 2,
            value: 30,
        },
    ];
    let runes = [RuneEntry {
        kind: 3,
        sub: 1,
        first: 80,
        second: 0,
        level: 1,
    }];
    let weapon = WeaponInfo {
        kind: 0,
        item: vnum(1),
        rarity: 7,
        upgrade: 13,
        fixed: false,
        level: 1,
        damage_min: 52,
        damage_max: 60,
        hit_rate: 30,
        crit_chance: 4,
        crit_damage: 70,
        ammo: 0,
        max_ammo: 0,
        price: 70,
        original: Nullable(None),
        shell_rarity: 0,
        bound: 0,
        shell_count: 2,
        shells: ShellList {
            value: 0,
            lines: Cow::Borrowed(&shells),
        },
        rune_level: 2,
        runes_ruined: false,
        rune_count: 1,
        runes: RuneList {
            lines: Cow::Borrowed(&runes),
            closing: 0,
        },
    };
    wire!(
        weapon.clone(),
        "e_info 0 1 7 13 0 1 52 60 30 4 70 0 0 70 -1 0 0 2 0 4.1.180 4.2.30 2 0 1 3.1.80.0.1 0",
        WeaponInfo<'_>
    );
    // Without lines the shell part is its leading value and the rune part its closing number.
    let plain = WeaponInfo {
        shell_count: 0,
        shells: ShellList::default(),
        rune_level: 0,
        rune_count: 0,
        runes: RuneList::default(),
        ..weapon
    };
    wire!(
        plain,
        "e_info 0 1 7 13 0 1 52 60 30 4 70 0 0 70 -1 0 0 0 0 0 0 0 0",
        WeaponInfo<'_>
    );
}

#[test]
fn e_info_of_armour_costumes_and_fashion() {
    let armor = ArmorInfo {
        kind: 2,
        item: vnum(12),
        rarity: 0,
        upgrade: 5,
        fixed: false,
        level: 1,
        melee_defence: 10,
        ranged_defence: 8,
        magic_defence: 4,
        dodge: 6,
        price: 80,
        original: Nullable(None),
        shell_rarity: 0,
        bound: 9,
        shell_count: 0,
        shells: ShellList::default(),
        rune_level: 0,
        runes_ruined: false,
        rune_count: 0,
        runes: RuneList::default(),
    };
    wire!(
        armor,
        "e_info 2 12 0 5 0 1 10 8 4 6 80 -1 0 9 0 0 0 0 0 0",
        ArmorInfo<'_>
    );
    let suit = CostumeSuitInfo {
        kind: 2,
        item: vnum(40),
        rarity: 0,
        upgrade: 0,
        fixed: false,
        level: 1,
        melee_defence: 0,
        ranged_defence: 0,
        magic_defence: 0,
        dodge: 0,
        price: 0,
        unknown_11: -1,
        not_bound: true,
        hours_left: -1,
        skin: 0,
    };
    wire!(suit, "e_info 2 40 0 0 0 1 0 0 0 0 0 -1 1 -1 0", CostumeSuitInfo);
    let hat = CostumeHatInfo {
        kind: 3,
        item: vnum(41),
        level: 1,
        melee_defence: 0,
        ranged_defence: 0,
        magic_defence: 0,
        dodge: 0,
        fire: 0,
        water: 0,
        light: 0,
        shadow: 0,
        price: 0,
        unknown_12: -1,
        not_bound: false,
        hours_left: 720,
        skin: 0,
    };
    wire!(hat, "e_info 3 41 1 0 0 0 0 0 0 0 0 0 -1 0 720 0", CostumeHatInfo);
    let gloves = FashionInfo {
        kind: 3,
        item: vnum(20),
        level: 10,
        melee_defence: 3,
        ranged_defence: 3,
        magic_defence: 3,
        dodge: 0,
        fire: 5,
        water: 0,
        light: 0,
        shadow: 2,
        price: 300,
        upgrade: 0,
        unknown_13: 0,
        unknown_14: -1,
    };
    wire!(gloves, "e_info 3 20 10 3 3 3 0 5 0 0 2 300 0 0 -1", FashionInfo);
}

#[test]
fn e_info_of_jewellery_and_fairies() {
    let ring = JewelryInfo {
        kind: 4,
        item: vnum(30),
        level: 20,
        max_cellon_level: 5,
        max_cellons: 3,
        cellon_count: 0,
        price: 500,
        cellons: None,
    };
    wire!(ring.clone(), "e_info 4 30 20 5 3 0 500", JewelryInfo<'_>);
    // Review R1-8: a standalone shell, without lines and with two.
    let shell = ShellInfo {
        kind: 9,
        item: vnum(565),
        upgrade: 70,
        rarity: 7,
        price: 1000,
        shell_count: 0,
        shells: None,
    };
    wire!(shell.clone(), "e_info 9 565 70 7 1000 0", ShellInfo<'_>);
    let lines = [
        ShellEntry {
            rank: 1,
            option: 9,
            value: 8,
        },
        ShellEntry {
            rank: 4,
            option: 51,
            value: -3,
        },
    ];
    wire!(
        ShellInfo {
            shell_count: 2,
            shells: Some(ShellLines(Cow::Borrowed(&lines))),
            ..shell
        },
        "e_info 9 565 70 7 1000 2 1.9.8 4.51.-3",
        ShellInfo<'_>
    );
    let lines = [
        CellonEntry {
            option: 0,
            level: 5,
            value: 400,
        },
        CellonEntry {
            option: 3,
            level: 5,
            value: 12,
        },
    ];
    let with_cellons = JewelryInfo {
        cellon_count: 2,
        cellons: Some(CellonList(Cow::Borrowed(&lines))),
        ..ring
    };
    wire!(with_cellons, "e_info 4 30 20 5 3 2 500 0 5 400 3 5 12", JewelryInfo<'_>);
    let amulet = AmuletInfo {
        kind: 4,
        item: vnum(31),
        level: 1,
        duration: 36_000,
        left_kind: 0,
        unknown_5: 0,
        price: 0,
    };
    wire!(amulet, "e_info 4 31 1 36000 0 0 0", AmuletInfo);
    let fairy = FairyInfo {
        kind: 4,
        item: vnum(50),
        element: 1,
        rate: 30,
        unknown_4: 0,
        xp: 0,
        price: 1000,
        trade: 0,
        state: 0,
        monsters_left: 0,
        bound: 0,
        runes_downgraded: false,
        fixed: false,
        unknown_13: 0,
    };
    wire!(fairy, "e_info 4 50 1 30 0 0 1000 0 0 0 0 0 0 0", FairyInfo);
}

#[test]
fn slinfo_of_a_card_without_points() {
    let card = SpecialistCardInfo {
        kind: 0,
        item: vnum(901),
        morph: 1,
        level: 1,
        job_level: 20,
        reputation_level: 6,
        unknown_6: 0,
        speed: 0,
        unknown_8: Numbers::default(),
        points: 3,
        fire: 4,
        water: 13,
        light: 0,
        shadow: 0,
        xp: 0,
        xp_needed: 0,
        skills: SkillList::default(),
        transport: 0,
        free_points: 0,
        spent: Numbers::default(),
        upgrade: 0,
        unknown_28: -1,
        unknown_29: 0,
        destroyed: false,
        shell_points: Numbers::default(),
        stone_upgrade: 0,
        stones: Numbers::default(),
        gem_element: 0,
        wings: 0,
        wings_look: 0,
        wings_resettable: false,
    };
    wire!(
        card.clone(),
        "slinfo 0 901 1 1 20 6 0 0 0 0 0 0 0 3 4 13 0 0 0 0 -1 0 0 0 0 0 0 0 -1 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0 0",
        SpecialistCardInfo<'_>
    );
    let skills = [SkillVnum::new(901), SkillVnum::new(902)];
    let with_skills = SpecialistCardInfo {
        skills: SkillList(Cow::Borrowed(&skills)),
        ..card
    };
    round_trip!(with_skills, SpecialistCardInfo<'_>);
}

/// `pslinfo`: a partner card with one skill learned at rank 7 (the reference's layout: `0.0` for an empty slot).
#[test]
fn pslinfo_of_a_partner_card() {
    use packets::companions::{PartnerSkillMark, PartnerSkillMarks};
    let card = PartnerCardInfo {
        item: vnum(1055),
        element: 2,
        element_rate: 20,
        level: 1,
        speed: 2,
        fire: 0,
        water: 7,
        light: 0,
        shadow: 0,
        skills: PartnerSkillMarks(Some([
            PartnerSkillMark::default(),
            PartnerSkillMark { skill: 311, rank: 7 },
            PartnerSkillMark::default(),
        ])),
        stone_upgrade: 0,
        stones: Numbers::default(),
    };
    wire!(
        card,
        "pslinfo 1055 2 20 1 2 0 7 0 0 0.0 311.7 0.0 0 0 0 0 0 0 0 0 0",
        PartnerCardInfo
    );
}

#[test]
fn dialogs_and_the_fairy() {
    let question = Question {
        answer: DialogAnswer {
            header: "wear",
            arguments: Cow::Borrowed(&[3, 0, 1]),
        },
        message: ChatText::new("Do you want to wear that item?"),
    };
    wire!(question, "qna #wear^3^0^1 Do you want to wear that item?", Question<'_>);
    let dialog = Dialog {
        yes: DialogAnswer {
            header: "b_i",
            arguments: Cow::Borrowed(&[0, 5, 1]),
        },
        no: DialogAnswer {
            header: "b_i",
            arguments: Cow::Borrowed(&[0, 0, 5]),
        },
        message: ChatText::new("Do you want to delete this item?"),
    };
    wire!(
        dialog,
        "dlg #b_i^0^5^1 #b_i^0^0^5 Do you want to delete this item?",
        Dialog<'_>
    );
    assert!(
        decode_line::<Question<'_>>("qna wear^3 text").is_err(),
        "an answer starts with #"
    );
    let none = FairyLook {
        kind: 1,
        character: CharacterId::new(5),
        fairy: 0,
        element: 0,
        rate: 0,
        morph: 0,
    };
    wire!(none, "pairy 1 5 0 0 0 0", FairyLook);
    let fire = FairyLook {
        fairy: 4,
        element: 1,
        rate: 30,
        morph: 2,
        ..none
    };
    wire!(fire, "pairy 1 5 4 1 30 2", FairyLook);
}

#[test]
fn item_packets_round_trip() {
    let mut rng = Rng::new(0x17E5);
    for _ in 0..200 {
        let pocket = Pocket::ALL[rng.below(Pocket::ALL.len())];
        let mut entries = Vec::new();
        for slot in 0..rng.below(6) as u8 {
            let item = vnum(1 + rng.next() as u32 % 20_000);
            let entry = match rng.below(5) {
                0 => PocketEntry::Empty { slot },
                _ => match pocket {
                    Pocket::Equipment => PocketEntry::Gear {
                        slot,
                        item,
                        rarity: (rng.below(11) as i8) - 2,
                        upgrade: rng.next() as u16,
                        extra: rng.next() as u8,
                        runes: (rng.below(2) == 0).then(|| rng.next() as u8),
                    },
                    Pocket::Main | Pocket::Etc => PocketEntry::Stack {
                        slot,
                        item,
                        amount: rng.next() as u16,
                    },
                    Pocket::Miniland => PocketEntry::Miniland {
                        slot,
                        item,
                        amount: rng.next() as u16,
                    },
                    Pocket::Specialist | Pocket::Costume => PocketEntry::Card {
                        slot,
                        item,
                        rarity: rng.next() as i8,
                        upgrade: rng.next() as u8,
                        extra: rng.next() as u8,
                    },
                },
            };
            entries.push(entry);
        }
        if let Some(&entry) = entries.first() {
            round_trip!(PocketSlot { pocket, entry }, PocketSlot);
        }
        // A list holds no emptied slot (the inventory lists what is there).
        entries.retain(|entry| !matches!(entry, PocketEntry::Empty { .. }));
        round_trip!(
            PocketList {
                pocket,
                items: Cow::Owned(entries),
            },
            PocketList<'_>
        );
        let shells: Vec<ShellEntry> = (0..rng.below(5))
            .map(|_| ShellEntry {
                rank: rng.next() as u8,
                option: rng.next() as u8,
                value: rng.next() as i32,
            })
            .collect();
        let runes: Vec<RuneEntry> = (0..rng.below(5))
            .map(|_| RuneEntry {
                kind: rng.next() as u8,
                sub: rng.next() as u8,
                first: rng.next() as i32,
                second: rng.next() as i32,
                level: rng.next() as u8,
            })
            .collect();
        let armor = ArmorInfo {
            kind: 2,
            item: vnum(rng.next() as u32),
            rarity: rng.next() as i8,
            upgrade: rng.next() as u8,
            fixed: rng.below(2) == 0,
            level: rng.next() as u8,
            melee_defence: rng.next() as i32,
            ranged_defence: rng.next() as i32,
            magic_defence: rng.next() as i32,
            dodge: rng.next() as i32,
            price: rng.next(),
            original: Nullable((rng.below(2) == 0).then(|| vnum(rng.next() as u32 % 100_000))),
            shell_rarity: rng.next() as i8,
            bound: rng.next(),
            shell_count: shells.len() as u8,
            shells: ShellList {
                value: rng.next() as u8,
                lines: Cow::Owned(shells),
            },
            rune_level: rng.next() as u8,
            runes_ruined: rng.below(2) == 0,
            rune_count: runes.len() as u8,
            runes: RuneList {
                lines: Cow::Owned(runes),
                closing: rng.next() as i32,
            },
        };
        round_trip!(armor, ArmorInfo<'_>);
        let cellons: Vec<CellonEntry> = (0..rng.below(4))
            .map(|_| CellonEntry {
                option: rng.next() as u8,
                level: rng.next() as u8,
                value: rng.next() as i32,
            })
            .collect();
        let jewel = JewelryInfo {
            kind: 4,
            item: vnum(rng.next() as u32),
            level: rng.next() as u8,
            max_cellon_level: rng.next() as u8,
            max_cellons: rng.next() as u8,
            cellon_count: cellons.len() as u8,
            price: rng.next(),
            cellons: (!cellons.is_empty()).then_some(CellonList(Cow::Owned(cellons))),
        };
        round_trip!(jewel, JewelryInfo<'_>);
        let answer: Vec<i64> = (0..rng.below(4)).map(|_| rng.next() as i64).collect();
        round_trip!(
            Question {
                answer: DialogAnswer {
                    header: "wear",
                    arguments: Cow::Owned(answer),
                },
                message: ChatText::new("a b"),
            },
            Question<'_>
        );
    }
}
