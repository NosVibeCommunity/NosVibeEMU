//! The game codes of `ids` are wire and storage formats: these tests pin them.

use ids::{Class, Gender, HairColor, HairStyle, UnknownCode};

/// Source: reference server, class enum (the client's numbers).
#[test]
fn class_codes_are_the_games() {
    let expected = [
        (Class::Adventurer, 0),
        (Class::Swordsman, 1),
        (Class::Archer, 2),
        (Class::Mage, 3),
        (Class::MartialArtist, 4),
    ];
    for (class, code) in expected {
        assert_eq!(class.code(), code);
        assert_eq!(Class::try_from(code), Ok(class));
    }
    assert_eq!(Class::try_from(5), Err(UnknownCode(5)));
    assert_eq!(Class::from_code(u8::MAX), None);
}

/// Source: reference server, gender enum; `2` (unisex) is for items only.
#[test]
fn gender_codes_are_the_games() {
    assert_eq!(u8::from(Gender::Male), 0);
    assert_eq!(u8::from(Gender::Female), 1);
    assert_eq!(Gender::try_from(1), Ok(Gender::Female));
    assert_eq!(Gender::try_from(2), Err(UnknownCode(2)));
}

/// Hair codes keep any number: items reach codes the creation screen does not offer.
#[test]
fn hair_keeps_every_code() {
    assert_eq!(HairStyle::B.code(), 1);
    assert_eq!(HairStyle::JELLY_ROLLS.code(), 15);
    assert_eq!(u8::from(HairStyle::from(200)), 200);
    assert_eq!(HairColor::new(9).code(), 9);
    assert_eq!(HairColor::from(255), HairColor::new(255));
}

/// Source: reference server, portal type enum (the codes `gp` carries).
#[test]
fn portal_type_codes_are_the_clients() {
    use ids::PortalType;
    assert_eq!(PortalType::MAP.code(), -1);
    assert_eq!(PortalType::TIME_SPACE_NORMAL.code(), 0);
    assert_eq!(PortalType::EFFECT.code(), 9);
    assert_eq!(PortalType::TIME_SPACE.code(), 12);
    assert_eq!(PortalType::SHOP_TELEPORT.code(), 20);
    assert_eq!(i8::from(PortalType::from(-100)), -100);
}

/// Text tables name the content's text files (`texts/<lang>/<table>.txt`, `docs/plan/phase-4.md` D59): each name
/// reads back as its table and no two tables share one.
#[test]
fn text_table_names_read_back() {
    for table in ids::TextTable::ALL {
        assert_eq!(ids::TextTable::from_name(table.name()), Some(table));
    }
    assert_eq!(ids::TextTable::from_name("Item"), None);
    let key = ids::TextKey::new(ids::TextTable::Item, 3);
    assert_eq!(key.to_string(), "item:zts3e");
}
