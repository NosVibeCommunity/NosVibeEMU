//! The storage rules of names and slots (`docs/spec/characters/data.md`, "Name rules").

use persistence::{CharacterName, CharacterNameError, LoginName, LoginNameError};

#[test]
fn character_names_follow_the_reference_pattern() {
    // Reference server: character creation, `^[a-zA-Z0-9_\-\*]*$`.
    for name in ["a", "Abc", "x_y-z*", "0123456789", "___", &"N".repeat(30)] {
        assert!(CharacterName::new(name).is_ok(), "{name:?}");
    }
    assert_eq!(CharacterName::new(""), Err(CharacterNameError::Empty));
    assert_eq!(CharacterName::new(&"N".repeat(31)), Err(CharacterNameError::TooLong));
    for name in ["two words", "tab\t", "dot.", "é", "Ä", "a+b", "名前"] {
        assert_eq!(
            CharacterName::new(name),
            Err(CharacterNameError::InvalidCharacter),
            "{name:?}"
        );
    }
}

#[test]
fn character_names_compare_without_ascii_case() {
    let name = |s| CharacterName::new(s).unwrap();
    assert!(name("Hero").same_as(&name("hERO")));
    assert!(name("a_b").same_as(&name("A_B")));
    // `_` is a character like any other, not a wildcard (the reference server's ILIKE lookup treats it as one).
    assert!(!name("a_b").same_as(&name("axb")));
    assert!(!name("Hero").same_as(&name("Hero1")));
}

#[test]
fn login_names_are_printable_ascii_without_spaces_or_carets() {
    for name in ["a", "0", "Admin", "user.name@example", "~!#", &"l".repeat(32)] {
        assert!(LoginName::new(name).is_ok(), "{name:?}");
    }
    assert_eq!(LoginName::new(""), Err(LoginNameError::Empty));
    assert_eq!(LoginName::new(&"l".repeat(33)), Err(LoginNameError::TooLong));
    // The channel handshake reads the account line's first word, and `^` separates words there like a space
    // (sessions spec §3): such an account could sign in but never enter a channel.
    for name in ["two words", "tab\t", "é", "\u{7f}", "a^b", "^"] {
        assert_eq!(LoginName::new(name), Err(LoginNameError::InvalidCharacter), "{name:?}");
    }
}
