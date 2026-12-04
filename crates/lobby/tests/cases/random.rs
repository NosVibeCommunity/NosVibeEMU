//! Secrets from the operating system's generator.

use lobby::random::{hex_token, launcher_code};

#[test]
fn launcher_codes_have_the_shape_of_a_guid() {
    let code = launcher_code().unwrap();
    assert_eq!(code.len(), 36);
    for (i, c) in code.chars().enumerate() {
        if matches!(i, 8 | 13 | 18 | 23) {
            assert_eq!(c, '-');
        } else {
            assert!(c.is_ascii_hexdigit() && !c.is_ascii_uppercase(), "{code}");
        }
    }
    assert_ne!(code, launcher_code().unwrap());
}

#[test]
fn tokens_are_64_hex_digits_and_differ() {
    let token = hex_token().unwrap();
    assert_eq!(token.len(), 64);
    assert!(
        token.chars().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase()),
        "{token}"
    );
    assert_ne!(token, hex_token().unwrap());
}
