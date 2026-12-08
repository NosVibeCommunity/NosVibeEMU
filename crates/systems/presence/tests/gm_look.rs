//! The values a game master's look commands take (`docs/spec/world/visibility.md` §6): the gender words, the size and
//! zoom words (1 to 255, `off`), the hair styles of the reference server's enum (an adventurer's at most 1).

use ids::{Class, Gender};
use system_presence::gm_look::{HAIR_STYLES, gender_name, hair_style_allowed, parse_gender, parse_override};

#[test]
fn gender_words_both_ways() {
    for gender in [Gender::Male, Gender::Female] {
        assert_eq!(parse_gender(gender_name(gender)), Some(gender));
    }
    assert_eq!(parse_gender("unisex"), None, "a character is never unisex");
}

#[test]
fn size_and_zoom_words() {
    assert_eq!(parse_override("off"), Some(None));
    assert_eq!(parse_override("1"), Some(Some(1)));
    assert_eq!(parse_override("100"), Some(Some(100)));
    assert_eq!(parse_override("255"), Some(Some(255)));
    for bad in ["0", "256", "-1", "big", ""] {
        assert_eq!(parse_override(bad), None, "{bad:?}");
    }
}

#[test]
fn hair_styles_by_class() {
    assert!(hair_style_allowed(Class::Swordsman, 15));
    assert!(hair_style_allowed(Class::Adventurer, 1));
    assert!(!hair_style_allowed(Class::Adventurer, 2), "an adventurer: 0 or 1");
    for gap in 5..10 {
        assert!(!hair_style_allowed(Class::Mage, gap), "{gap} is not a style");
    }
    assert!(!hair_style_allowed(Class::Mage, 16));
    assert_eq!(HAIR_STYLES.len(), 11);
}
