//! The map-join packets (`packets::world`), character for character as the reference server writes them.
//!
//! Every line here was produced by the reference server's own packet classes, filled with the values of the packet
//! next to it (and, for its pre-built fields, by its generators' formats: the worn items list and the two forms of
//! the upgrade-and-rarity field).

use std::borrow::Cow;

use ids::{CharacterId, Class, Gender, HairColor, HairStyle, ItemVnum, MapId, PortalId, PortalType};
use packets::entity::EntityRef;
use packets::world::{
    Appearance, CameraZoom, CharacterInfo, CharacterMode, CharacterScale, ClientMap, EntityOut, EquipmentList,
    EquippedItem, EquippedItems, FamilyRef, GenderChanged, Invisibility, Levels, MapArrival, MapClear, MapLeft,
    PaddedUpgradeRarity, PlayerIn, PlayerTag, PortalOnMap, Statistics, UpgradeRarity, Vitals, WornItems,
};
use proto::{DecodeErrorKind, Nullable, decode_line};

use crate::support::wire;

const ALICE: CharacterId = CharacterId::new(42);
const BOB: CharacterId = CharacterId::new(9001);

fn item(vnum: u32) -> Nullable<ItemVnum> {
    Nullable(Some(ItemVnum::new(vnum)))
}

fn marks(upgrade: u8, rarity: i8) -> UpgradeRarity {
    UpgradeRarity::new(upgrade, rarity).unwrap()
}

/// The gear of the "dressed" lines: a hidden hat, armour 1, weapon 11, a hidden costume hat.
fn dressed() -> WornItems {
    WornItems {
        hat: item(0),
        armor: item(1),
        main_weapon: item(11),
        costume_hat: item(0),
        ..WornItems::default()
    }
}

#[test]
fn c_info_without_and_with_a_group_and_family() {
    let plain = CharacterInfo {
        name: "Alice",
        unknown_1: "-",
        group: Nullable(None),
        family: Nullable(None),
        family_name: "-",
        character: ALICE,
        authority: 0,
        gender: Gender::Female,
        hair_style: HairStyle::new(2),
        hair_color: HairColor::new(5),
        class: Class::Mage,
        reputation_icon: 1,
        compliment: 0,
        morph: 0,
        invisible: false,
        family_level: 0,
        specialist_upgrade: 0,
        morph_upgrade: 0,
        arena_winner: 0,
    };
    wire!(
        plain,
        "c_info Alice - -1 -1 - 42 0 1 2 5 3 1 0 0 0 0 0 0 0",
        CharacterInfo<'_>
    );

    let full = CharacterInfo {
        name: "Bob",
        group: Nullable(Some(7)),
        family: Nullable(Some(FamilyRef {
            family: 12,
            unknown_1: -1,
        })),
        family_name: "Wolves(Head)",
        character: BOB,
        authority: 3,
        gender: Gender::Male,
        hair_style: HairStyle::new(1),
        hair_color: HairColor::new(9),
        class: Class::MartialArtist,
        reputation_icon: -3,
        compliment: 15,
        morph: 1564,
        invisible: true,
        family_level: 4,
        specialist_upgrade: 10,
        morph_upgrade: 12,
        arena_winner: 1,
        ..plain
    };
    wire!(
        full,
        "c_info Bob - 7 12.-1 Wolves(Head) 9001 3 0 1 9 4 -3 15 1564 1 4 10 12 1",
        CharacterInfo<'_>
    );
}

#[test]
fn c_mode_of_the_player() {
    let mode = CharacterMode {
        entity: EntityRef::player(ALICE),
        morph: 0,
        morph_upgrade: 0,
        morph_upgrade_2: 0,
        arena_winner: 0,
        size: 100,
        wings_morph: 0,
    };
    wire!(mode, "c_mode 1 42 0 0 0 0 100 0", CharacterMode);
    let morphed = CharacterMode {
        morph: 200,
        morph_upgrade: 3,
        morph_upgrade_2: 4,
        arena_winner: 1,
        size: 120,
        wings_morph: 7,
        ..mode
    };
    wire!(morphed, "c_mode 1 42 200 3 4 1 120 7", CharacterMode);
}

/// The game master's look packets: `p_sex` (the gender code), `char_sc` (entity type, ID, size), `guri 15` (the zoom
/// and two zeros), as the reference server's gender, scale and zoom generators write them.
#[test]
fn p_sex_char_sc_and_zoom() {
    wire!(GenderChanged { gender: Gender::Female }, "p_sex 1", GenderChanged);
    wire!(GenderChanged { gender: Gender::Male }, "p_sex 0", GenderChanged);
    wire!(
        CharacterScale {
            entity: EntityRef::player(ALICE),
            size: CharacterScale::PLAYER_NORMAL,
        },
        "char_sc 1 42 100",
        CharacterScale
    );
    wire!(
        CharacterScale {
            entity: EntityRef::player(BOB),
            size: 30,
        },
        "char_sc 1 9001 30",
        CharacterScale
    );
    wire!(CameraZoom::new(40), "guri 15 40 0 0", CameraZoom);
    wire!(CameraZoom::new(0), "guri 15 0 0 0", CameraZoom);
}

#[test]
fn eq_naked_and_dressed() {
    let naked = Appearance {
        character: ALICE,
        gm_mode: 0,
        gender: Gender::Male,
        hair_style: HairStyle::new(1),
        hair_color: HairColor::new(3),
        class: Class::Adventurer,
        worn: WornItems::default(),
        main_weapon: PaddedUpgradeRarity(UpgradeRarity::NONE),
        armor: PaddedUpgradeRarity(UpgradeRarity::NONE),
    };
    wire!(
        naked,
        "eq 42 0 0 1 3 0 -1.-1.-1.-1.-1.-1.-1.-1.-1.-1.-1 00 00",
        Appearance
    );
    let dressed = Appearance {
        gm_mode: 6,
        gender: Gender::Female,
        hair_style: HairStyle::new(2),
        hair_color: HairColor::new(7),
        class: Class::Archer,
        worn: dressed(),
        main_weapon: PaddedUpgradeRarity(marks(5, 7)),
        armor: PaddedUpgradeRarity(marks(0, -2)),
        ..naked
    };
    wire!(
        dressed,
        "eq 42 6 1 2 7 2 0.1.11.-1.-1.-1.-1.0.-1.-1.-1 57 0-2",
        Appearance
    );
}

#[test]
fn equip_without_and_with_items() {
    let empty = EquippedItems {
        main_weapon: UpgradeRarity::NONE,
        armor: UpgradeRarity::NONE,
        items: None,
    };
    wire!(empty, "equip 0 0", EquippedItems<'_>);
    let items = [
        EquippedItem {
            slot: 0,
            item: ItemVnum::new(11),
            rarity: 7,
            upgrade: 5,
            unknown_4: 0,
            rune_upgrade: 0,
        },
        EquippedItem {
            slot: 1,
            item: ItemVnum::new(1),
            rarity: 3,
            upgrade: 0,
            unknown_4: 0,
            rune_upgrade: 2,
        },
    ];
    let worn = EquippedItems {
        main_weapon: marks(5, 7),
        armor: marks(0, 3),
        items: Some(EquipmentList(Cow::Borrowed(&items))),
    };
    wire!(worn, "equip 57 3 0.11.7.5.0.0 1.1.3.0.0.2", EquippedItems<'_>);
}

#[test]
fn lev_at_level_one_and_high() {
    let first = Levels {
        level: 1,
        level_xp: 0,
        job_level: 1,
        job_level_xp: 0,
        level_xp_max: 300,
        job_level_xp_max: 2200,
        reputation: 0,
        cp: 0,
        hero_level_xp: 0,
        hero_level: 0,
        hero_level_xp_max: 0,
        unknown_11: 0,
    };
    wire!(first, "lev 1 0 1 0 300 2200 0 0 0 0 0 0", Levels);
    let high = Levels {
        level: 99,
        level_xp: 123_456,
        job_level: 80,
        job_level_xp: 5_000_000,
        level_xp_max: 9_999_999,
        job_level_xp_max: 70_000_000,
        reputation: -500,
        cp: 12,
        hero_level_xp: 77,
        hero_level: 50,
        hero_level_xp_max: 1_000_000,
        unknown_11: 0,
    };
    wire!(
        high,
        "lev 99 123456 80 5000000 9999999 70000000 -500 12 77 50 1000000 0",
        Levels
    );
}

#[test]
fn stat_with_options() {
    let fresh = Vitals {
        hp: 221,
        hp_max: 221,
        mp: 60,
        mp_max: 60,
        transformed: false,
        options: 1024,
    };
    wire!(fresh, "stat 221 221 60 60 0 1024", Vitals);
    // Pet and partner auto-revive off, cannot attack, cannot move, one option bit.
    let options = Vitals {
        hp: 1,
        hp_max: 5000,
        mp: 0,
        mp_max: 3000,
        transformed: true,
        options: 64 + 128 + 131_072 + 262_144 + 8192,
    };
    wire!(options, "stat 1 5000 0 3000 1 401600", Vitals);
}

#[test]
fn sc_with_negative_resistances() {
    let stats = Statistics {
        main_attack_type: 0,
        main_weapon_upgrade: 0,
        main_min_damage: 10,
        main_max_damage: 20,
        main_hit_rate: 30,
        main_critical_chance: 4,
        main_critical_damage: 70,
        secondary_attack_type: 1,
        secondary_weapon_upgrade: 0,
        secondary_min_damage: 5,
        secondary_max_damage: 9,
        secondary_hit_rate: 11,
        secondary_critical_chance: 0,
        secondary_critical_damage: 0,
        armor_upgrade: 0,
        melee_defense: 3,
        melee_dodge: 4,
        ranged_defense: 5,
        ranged_dodge: 6,
        magic_defense: 7,
        fire_resistance: 0,
        water_resistance: -5,
        light_resistance: 12,
        shadow_resistance: 0,
    };
    wire!(
        stats,
        "sc 0 0 10 20 30 4 70 1 0 5 9 11 0 0 0 3 4 5 6 7 0 -5 12 0",
        Statistics
    );
}

#[test]
fn at_for_a_player_and_a_game_master() {
    let player = MapArrival {
        character: ALICE,
        map: MapId::new(1),
        x: 79,
        y: 116,
        direction: 2,
        gm_flag: 0,
        music: 1,
        unknown_7: -1,
    };
    wire!(player, "at 42 1 79 116 2 0 1 -1", MapArrival);
    let gm = MapArrival {
        character: BOB,
        map: MapId::new(145),
        x: 51,
        y: 41,
        gm_flag: 2,
        music: 3001,
        ..player
    };
    wire!(gm, "at 9001 145 51 41 2 2 3001 -1", MapArrival);
}

#[test]
fn c_map_entering_and_leaving() {
    let entering = ClientMap {
        unknown_0: 0,
        name_id: 2004,
        entering: true,
    };
    wire!(entering, "c_map 0 2004 1", ClientMap);
    let leaving = ClientMap {
        name_id: 1,
        entering: false,
        ..entering
    };
    wire!(leaving, "c_map 0 1 0", ClientMap);
}

#[test]
fn gp_open_and_disabled() {
    let open = PortalOnMap {
        x: 10,
        y: 20,
        destination: MapId::new(2),
        portal_type: PortalType::MAP,
        portal: PortalId::new(0),
        disabled: false,
    };
    wire!(open, "gp 10 20 2 -1 0 0", PortalOnMap);
    let disabled = PortalOnMap {
        x: 0,
        y: 1,
        destination: MapId::new(145),
        portal_type: PortalType::TIME_SPACE,
        portal: PortalId::new(3),
        disabled: true,
    };
    wire!(disabled, "gp 0 1 145 12 3 1", PortalOnMap);
}

fn alice_in() -> PlayerIn<'static> {
    PlayerIn {
        kind: PlayerTag,
        name: "Alice",
        unknown_2: "-",
        character: ALICE,
        x: 79,
        y: 116,
        direction: 2,
        gm_flag: 0,
        gender: Gender::Female,
        hair_style: HairStyle::new(2),
        hair_color: HairColor::new(5),
        class: Class::Mage,
        worn: WornItems::default(),
        hp_percent: 100,
        mp_percent: 100,
        sitting: false,
        group: Nullable(None),
        fairy_flag: 0,
        fairy_element: 0,
        fairy_boosted: false,
        fairy_morph: 0,
        no_entry_effect: false,
        morph: 0,
        main_weapon: UpgradeRarity::NONE,
        armor: UpgradeRarity::NONE,
        family: Nullable(None),
        family_name: "-",
        reputation_icon: 1,
        invisible: false,
        morph_upgrade: 0,
        faction: 0,
        morph_upgrade_2: 0,
        level: 1,
        family_level: 0,
        unknown_33: "0|0|0",
        arena_winner: 0,
        compliment: 0,
        size: 100,
        hero_level: 0,
        title: ItemVnum::new(0),
    }
}

#[test]
fn in_of_a_plain_and_a_fully_dressed_player() {
    wire!(
        alice_in(),
        "in 1 Alice - 42 79 116 2 0 1 2 5 3 -1.-1.-1.-1.-1.-1.-1.-1.-1.-1.-1 100 100 0 -1 0 0 0 0 0 0 0 0 -1 - 1 0 0 0 0 1 \
         0 0|0|0 0 0 100 0 0",
        PlayerIn<'_>
    );
    let bob = PlayerIn {
        name: "Bob",
        character: BOB,
        x: 5,
        y: 6,
        direction: 7,
        gm_flag: 2,
        gender: Gender::Male,
        hair_style: HairStyle::new(1),
        hair_color: HairColor::new(9),
        class: Class::MartialArtist,
        worn: WornItems {
            hat: item(4975),
            fairy: item(800),
            ..dressed()
        },
        hp_percent: 37,
        mp_percent: 0,
        sitting: true,
        group: Nullable(Some(7)),
        fairy_flag: 4,
        fairy_element: 2,
        fairy_boosted: true,
        fairy_morph: 14,
        no_entry_effect: true,
        morph: 1564,
        main_weapon: marks(5, 7),
        armor: marks(0, -2),
        family: Nullable(Some(FamilyRef {
            family: 12,
            unknown_1: -1,
        })),
        family_name: "Wolves",
        reputation_icon: -3,
        invisible: true,
        morph_upgrade: 12,
        faction: 4,
        morph_upgrade_2: 3,
        level: 99,
        family_level: 4,
        arena_winner: 1,
        compliment: 15,
        size: 120,
        hero_level: 50,
        title: ItemVnum::new(9300),
        ..alice_in()
    };
    wire!(
        bob,
        "in 1 Bob - 9001 5 6 7 2 0 1 9 4 4975.1.11.-1.-1.800.-1.0.-1.-1.-1 37 0 1 7 4 2 1 14 1 1564 57 -2 12.-1 Wolves -3 \
         1 12 4 3 99 4 0|0|0 1 15 120 50 9300",
        PlayerIn<'_>
    );
}

#[test]
fn another_layout_of_in_is_not_a_player() {
    // A monster's `in` (kind 3) has the same header; it must never read as a player.
    let monster = "in 3 333 1000001 10 10 2 100 100 0 0 0 -1 1 0 -1 - 0 -1 0 0 0 0 0 0 0 0";
    assert_eq!(
        decode_line::<PlayerIn<'_>>(monster).map_err(|e| (e.kind(), e.field())),
        Err((DecodeErrorKind::InvalidValue, "PlayerIn.kind"))
    );
}

#[test]
fn out_of_a_player() {
    wire!(
        EntityOut {
            entity: EntityRef::player(ALICE)
        },
        "out 1 42",
        EntityOut
    );
}

/// Laid out as the reference server's invisibility packet class: character, invisible, game master invisible.
#[test]
fn cl_of_a_player_of_a_linked_map() {
    wire!(
        Invisibility {
            character: ALICE,
            invisible: true,
            gm_invisible: false,
        },
        "cl 42 1 0",
        Invisibility
    );
}

#[test]
fn mapout_has_no_fields() {
    wire!(MapLeft, "mapout", MapLeft);
}

#[test]
fn mapclear_has_no_fields() {
    wire!(MapClear, "mapclear", MapClear);
}

#[test]
fn upgrade_and_rarity_read_both_forms() {
    let cases: [(&str, u8, i8); 11] = [
        ("0", 0, 0),
        ("00", 0, 0),
        ("7", 0, 7),
        ("07", 0, 7),
        ("57", 5, 7),
        ("108", 10, 8),
        ("10", 1, 0),
        ("-2", 0, -2),
        ("0-2", 0, -2),
        ("5-2", 5, -2),
        ("2559", 255, 9),
    ];
    for (text, upgrade, rarity) in cases {
        let line = format!("equip {text} 0");
        let packet = decode_line::<EquippedItems<'_>>(&line).unwrap_or_else(|e| panic!("{text:?}: {e}"));
        assert_eq!(packet.main_weapon, marks(upgrade, rarity), "{text:?}");
    }
}

#[test]
fn upgrade_and_rarity_refuse_what_is_not_one_of_the_forms() {
    for text in [
        "-", "5-", "--2", "5--2", "1x", "+5", "x7", "2560", "-10", "1-10", "é", "5é",
    ] {
        let line = format!("equip {text} 0");
        let error = decode_line::<EquippedItems<'_>>(&line).map_err(|e| e.kind());
        assert_eq!(error, Err(DecodeErrorKind::InvalidNumber), "{text:?}");
    }
}

#[test]
fn upgrade_and_rarity_write_each_form() {
    let mut line = String::new();
    for (upgrade, rarity, compact, padded) in [
        (0, 0, "0", "00"),
        (0, 7, "7", "07"),
        (5, 7, "57", "57"),
        (10, 8, "108", "108"),
        (0, -2, "-2", "0-2"),
        (5, -2, "5-2", "5-2"),
    ] {
        line.clear();
        let marks = marks(upgrade, rarity);
        proto::encode_into(
            &EquippedItems {
                main_weapon: marks,
                armor: marks,
                items: None,
            },
            &mut line,
        );
        assert_eq!(line, format!("equip {compact} {compact}"));
        line.clear();
        proto::encode_into(
            &Appearance {
                main_weapon: PaddedUpgradeRarity(marks),
                armor: PaddedUpgradeRarity(marks),
                ..eq_template()
            },
            &mut line,
        );
        assert!(line.ends_with(&format!(" {padded} {padded}")), "{line:?}");
    }
}

fn eq_template() -> Appearance {
    Appearance {
        character: ALICE,
        gm_mode: 0,
        gender: Gender::Male,
        hair_style: HairStyle::new(0),
        hair_color: HairColor::new(0),
        class: Class::Adventurer,
        worn: WornItems::default(),
        main_weapon: PaddedUpgradeRarity::default(),
        armor: PaddedUpgradeRarity::default(),
    }
}

#[test]
fn a_rarity_of_two_digits_is_refused_when_built() {
    assert_eq!(UpgradeRarity::new(0, 10), None);
    assert_eq!(UpgradeRarity::new(0, -10), None);
    assert_eq!(UpgradeRarity::new(255, 9).map(UpgradeRarity::upgrade), Some(255));
    assert_eq!(UpgradeRarity::new(1, -9).map(UpgradeRarity::rarity), Some(-9));
}
