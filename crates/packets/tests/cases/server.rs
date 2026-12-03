//! What the server sends, character for character as the reference server writes it.

use std::borrow::Cow;

use ids::{ChannelId, CharacterSlot, ItemVnum, MonsterVnum, ServerId};
use packets::character::{Class, Gender, HairColor, HairStyle};
use packets::character_screen::{
    CharacterListEnd, CharacterListEntry, CharacterListEquipment, CharacterListMates, CharacterListStart,
    CharacterSelected, MATE_SLOTS, MateLook,
};
use packets::login::{
    ChannelEntry, ChannelList, ChannelLocation, CharacterCounts, LoginRefusal, LoginRefused, SERVER_LIST_UNKNOWN,
    ServerList,
};
use packets::ui::Info;
use proto::channel::SessionKey;
use proto::{Blank, Nullable, Packet, Region, Rest, decode_line, encode_into};

use crate::server_lists;

fn text<'a, P: Packet<'a>>(packet: &P) -> String {
    let mut out = String::new();
    encode_into(packet, &mut out);
    out
}

fn channels() -> Vec<ChannelEntry<'static>> {
    let entry = |address, port, load, server, channel, server_name| ChannelEntry {
        address,
        port,
        load,
        location: ChannelLocation {
            server: ServerId::new(server),
            channel: ChannelId::new(channel),
            server_name: Rest(server_name),
        },
    };
    vec![
        entry("127.0.0.1", 4001, 0, 1, 1, "Nos^Vibe"),
        entry("127.0.0.1", 4002, 10, 1, 2, "Nos^Vibe"),
        entry("10.0.0.2", 4011, 20, 2, 1, "Second"),
    ]
}

#[test]
fn the_server_list_matches_the_reference_builder_for_both_logins() {
    let cases = [
        (
            server_lists::PASSWORD_LOGIN,
            Region::English,
            "admin",
            CharacterCounts::PasswordLogin,
            2,
        ),
        (
            server_lists::LAUNCHER_LOGIN,
            Region::Polish,
            "player",
            CharacterCounts::LauncherLogin,
            4,
        ),
    ];
    for (expected, region, account, character_counts, key) in cases {
        let list = ServerList {
            blank: Blank,
            region,
            account,
            unknown: SERVER_LIST_UNKNOWN,
            character_counts,
            session_key: SessionKey::new(key).unwrap(),
            channels: ChannelList(Cow::Owned(channels())),
        };
        assert_eq!(text(&list), expected);
        assert_eq!(decode_line::<ServerList<'_>>(expected), Ok(list));
    }
}

#[test]
fn an_empty_server_list_has_only_the_end_mark() {
    let list = ServerList {
        blank: Blank,
        region: Region::English,
        account: "a",
        unknown: SERVER_LIST_UNKNOWN,
        character_counts: CharacterCounts::LauncherLogin,
        session_key: SessionKey::new(6).unwrap(),
        channels: ChannelList(Cow::Borrowed(&[])),
    };
    assert!(text(&list).ends_with(" 0 6 -1:-1:-1:10000.10000.1"));
}

#[test]
fn refusals_are_numbers() {
    let cases = [
        (LoginRefusal::OldClient, "failc 1"),
        (LoginRefusal::UnhandledError, "failc 2"),
        (LoginRefusal::Maintenance, "failc 3"),
        (LoginRefusal::AlreadyConnected, "failc 4"),
        (LoginRefusal::WrongCredentials, "failc 5"),
        (LoginRefusal::CantConnect, "failc 6"),
        (LoginRefusal::Banned, "failc 7"),
        (LoginRefusal::WrongCountry, "failc 8"),
        (LoginRefusal::WrongCaps, "failc 9"),
    ];
    for (reason, expected) in cases {
        assert_eq!(text(&LoginRefused { reason }), expected);
    }
}

#[test]
fn the_character_list_frame_and_the_answers() {
    assert_eq!(text(&CharacterListStart { unknown: 0 }), "clist_start 0");
    assert_eq!(text(&CharacterListEnd), "clist_end");
    assert_eq!(text(&CharacterSelected), "OK");
    assert_eq!(
        text(&Info {
            message: Rest("This name is already taken.")
        }),
        "info This name is already taken."
    );
}

#[test]
fn a_character_list_entry_follows_the_reference_field_order() {
    let mut mates = [None; MATE_SLOTS];
    mates[0] = Some(MateLook {
        skin: 0,
        monster: MonsterVnum::new(2105),
    });
    mates[1] = Some(MateLook {
        skin: 1102,
        monster: MonsterVnum::new(319),
    });
    let vnum = |v| Nullable(Some(ItemVnum::new(v)));
    let entry = CharacterListEntry {
        slot: CharacterSlot::new(2),
        name: "Hero",
        unknown_2: 0,
        gender: Gender::Female,
        hair_style: HairStyle::B,
        hair_color: HairColor(5),
        unknown_6: 0,
        class: Class::Swordsman,
        level: 55,
        hero_level: 0,
        equipment: CharacterListEquipment {
            hat: vnum(0),
            armor: vnum(12),
            weapon: vnum(1),
            ..CharacterListEquipment::default()
        },
        job_level: 20,
        act_progress_1: 1,
        act_progress_2: 1,
        mates: CharacterListMates(mates),
        hat_design: 0,
        can_rename: false,
    };
    // Order: slot, name, 0, gender, hair style, hair colour, 0, class, level, hero level,
    // hat.armour.weapon.secondary.mask.fairy.costume.costume hat, job level, 1, 1, 26 mates, hat design, rename.
    let expected = format!(
        "clist 2 Hero 0 1 1 5 0 1 55 0 0.12.1.-1.-1.-1.-1.-1 20 1 1 0.2105.1102.319{} 0 0",
        ".-1".repeat(MATE_SLOTS - 2)
    );
    assert_eq!(text(&entry), expected);
    assert_eq!(decode_line::<CharacterListEntry<'_>>(&expected), Ok(entry));
}
