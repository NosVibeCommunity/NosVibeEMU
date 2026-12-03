//! The rules that need no I/O, each against its source (`docs/spec/connection/login.md`,
//! `docs/spec/characters/selection.md`).

use ids::{AccountId, CharacterId, CharacterSlot, Class, Gender, HairColor, HairStyle};
use lobby::rules::{
    MAX_LAUNCHER_CODE, appearance_allowed, cooldown_minutes, decode_launcher_code, forbidden_word,
    martial_artist_allowed, name_length_allowed, new_name, password_allowed, slot_exists, version_accepted,
};
use persistence::{Character, CharacterName, Role, StartingValues};
use std::time::Duration;

#[test]
fn a_pinned_version_must_match_exactly_and_no_pin_accepts_all() {
    assert!(version_accepted(None, None));
    assert!(version_accepted(None, Some("anything")));
    assert!(version_accepted(Some("0.9.3.3207"), Some("0.9.3.3207")));
    assert!(!version_accepted(Some("0.9.3.3207"), Some("0.9.3.3206")));
    assert!(!version_accepted(Some("0.9.3.3207"), None));
}

#[test]
fn launcher_codes_are_hex_pairs_of_ascii() {
    let mut out = [0; MAX_LAUNCHER_CODE];
    // "ab-1" in hex, both cases.
    assert_eq!(decode_launcher_code("61622D31", &mut out), Some(&b"ab-1"[..]));
    assert_eq!(decode_launcher_code("61622d31", &mut out), Some(&b"ab-1"[..]));
    // Odd length, not hex, empty, blank.
    assert_eq!(decode_launcher_code("616", &mut out), None);
    assert_eq!(decode_launcher_code("6G", &mut out), None);
    assert_eq!(decode_launcher_code("", &mut out), None);
    assert_eq!(decode_launcher_code("2020", &mut out), None);
}

#[test]
fn launcher_codes_longer_than_the_limit_are_refused() {
    let mut out = [0; MAX_LAUNCHER_CODE];
    let longest = "41".repeat(MAX_LAUNCHER_CODE);
    assert_eq!(
        decode_launcher_code(&longest, &mut out).map(<[u8]>::len),
        Some(MAX_LAUNCHER_CODE)
    );
    let too_long = "41".repeat(MAX_LAUNCHER_CODE + 1);
    assert_eq!(decode_launcher_code(&too_long, &mut out), None);
}

#[test]
fn slots_0_to_3_exist() {
    assert!(slot_exists(CharacterSlot::new(0)));
    assert!(slot_exists(CharacterSlot::new(3)));
    assert!(!slot_exists(CharacterSlot::new(4)));
}

#[test]
fn players_names_have_3_to_14_characters_game_masters_any() {
    assert!(!name_length_allowed("ab", Role::Player));
    assert!(name_length_allowed("abc", Role::Player));
    assert!(name_length_allowed("abcdefghijklmn", Role::Player));
    assert!(!name_length_allowed("abcdefghijklmno", Role::Player));
    assert!(!name_length_allowed("ab", Role::Moderator));
    assert!(name_length_allowed("ab", Role::TrialGameMaster));
    assert!(name_length_allowed("abcdefghijklmnopqrst", Role::GameMaster));
}

#[test]
fn new_characters_have_hair_style_a_or_b_and_colour_0_to_9() {
    assert!(appearance_allowed(HairStyle::A, HairColor::new(0)));
    assert!(appearance_allowed(HairStyle::B, HairColor::new(9)));
    assert!(!appearance_allowed(HairStyle::B, HairColor::new(10)));
    assert!(!appearance_allowed(HairStyle::GEL, HairColor::new(0)));
}

#[test]
fn names_follow_the_pattern() {
    assert!(new_name("Hero_-*9").is_some());
    assert!(new_name("Héro").is_none());
    assert!(new_name("two words").is_none());
    assert!(new_name("").is_none());
}

#[test]
fn forbidden_words_are_found_without_case_for_players_and_trial_game_masters() {
    let words = vec!["admin".to_owned(), String::new()];
    assert_eq!(forbidden_word("xXAdMiNXx", Role::Player, &words), Some("admin"));
    assert_eq!(
        forbidden_word("xXAdMiNXx", Role::TrialGameMaster, &words),
        Some("admin")
    );
    assert_eq!(forbidden_word("xXAdMiNXx", Role::GameMaster, &words), None);
    // An empty word forbids nothing.
    assert_eq!(forbidden_word("Hero", Role::Player, &words), None);
}

#[test]
fn the_cooldown_shows_whole_minutes_rounded_up() {
    assert_eq!(cooldown_minutes(Duration::ZERO), None);
    assert_eq!(cooldown_minutes(Duration::from_millis(1)), Some(1));
    assert_eq!(cooldown_minutes(Duration::from_secs(60)), Some(1));
    assert_eq!(cooldown_minutes(Duration::from_millis(60_001)), Some(2));
    assert_eq!(cooldown_minutes(Duration::from_secs(20 * 60)), Some(20));
}

fn character(class: Class, level: u8) -> Character {
    let mut start = StartingValues::adventurer();
    start.stats.level = level;
    Character {
        id: CharacterId::new(1),
        account: AccountId::new(1),
        slot: CharacterSlot::new(0),
        name: CharacterName::new("Hero").unwrap(),
        class,
        gender: Gender::Male,
        hair_style: HairStyle::A,
        hair_color: HairColor::new(0),
        stats: start.stats,
        save_version: 0,
    }
}

#[test]
fn a_martial_artist_needs_a_character_of_level_80_and_no_martial_artist() {
    assert!(!martial_artist_allowed(&[]));
    assert!(!martial_artist_allowed(&[character(Class::Swordsman, 79)]));
    assert!(martial_artist_allowed(&[character(Class::Swordsman, 80)]));
    assert!(!martial_artist_allowed(&[
        character(Class::Swordsman, 99),
        character(Class::MartialArtist, 81)
    ]));
}

#[test]
fn a_password_is_one_word_of_printable_ascii_without_carets() {
    // The handshake sends the password in clear as the first word of a channel line, where `^` separates words like
    // a space (sessions spec §3); outside ASCII the client's codepage bytes and our UTF-8 digest would differ.
    for password in ["0", "secret", "p@ss!word~", &"x".repeat(64)] {
        assert!(password_allowed(password), "{password:?}");
    }
    for password in ["", "two words", "a^b", "tab\t", "pässword", "\u{7f}"] {
        assert!(!password_allowed(password), "{password:?}");
    }
}
