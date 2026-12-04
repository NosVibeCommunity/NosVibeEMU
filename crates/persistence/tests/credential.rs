//! What the client sends for a password, and the stored argon2id credential (`docs/spec/characters/data.md`,
//! "Credential").

use crate::support::{hasher, runtime};
use persistence::{ClientPasswordDigest, CredentialError, CredentialHasher, DigestError, HasherConfig, PasswordHash};

/// SHA-512 of the UTF-8 bytes, lower-case hex: the reference server's password digest (its string extension
/// `ToSha512`), the form its account table stores and its handshake compares.
const VECTORS: &[(&str, &str)] = &[
    (
        "test",
        "ee26b0dd4af7e749aa1a8ee3c10ae9923f618980772e473f8819a5d4940e0db27ac185f8a0e1d5f84f88bc887fd67b143732c304cc5fa9ad8e6f57f50028a8ff",
    ),
    (
        "pässwörd",
        "72c7fe1bd33b785746a9c94f9b80d2591cd38f3c13c8aa43f7537f32a2a8c5f9b5d1cee16b69f0212e0e39a94d83f57bcf3a26bae776007cebb01f0d6311273e",
    ),
    (
        "",
        "cf83e1357eefb8bdf1542850d66d8007d620e4050b5715dc83f4a921d36ce9ce47d0d13c5d85f2b0ff8318d2877eec2f63b931bd47417a81a538327af927da3e",
    ),
];

#[test]
fn the_clear_text_and_the_hex_forms_give_the_same_digest() {
    for (password, hex) in VECTORS {
        let typed = ClientPasswordDigest::from_password(password);
        assert_eq!(ClientPasswordDigest::from_hex(hex), Ok(typed.clone()), "{password:?}");
        // The reference server compares the login packet's hex without case.
        assert_eq!(
            ClientPasswordDigest::from_hex(&hex.to_uppercase()),
            Ok(typed),
            "{password:?}"
        );
    }
}

#[test]
fn malformed_hex_is_refused_with_its_position() {
    let good = VECTORS[0].1;
    assert_eq!(
        ClientPasswordDigest::from_hex(""),
        Err(DigestError::Length { found: 0 })
    );
    assert_eq!(
        ClientPasswordDigest::from_hex(&good[1..]),
        Err(DigestError::Length { found: 127 })
    );
    assert_eq!(
        ClientPasswordDigest::from_hex(&format!("{good}0")),
        Err(DigestError::Length { found: 129 })
    );
    for at in [0, 1, 64, 127] {
        let mut bad = good.to_owned();
        bad.replace_range(at..=at, "g");
        assert_eq!(
            ClientPasswordDigest::from_hex(&bad),
            Err(DigestError::NotHex { at }),
            "at {at}"
        );
    }
    // 128 bytes but not 128 characters: a multi-byte character is not a digit.
    let wide = format!("é{}", &good[2..]);
    assert_eq!(
        ClientPasswordDigest::from_hex(&wide),
        Err(DigestError::NotHex { at: 0 })
    );
}

#[test]
fn a_hash_verifies_its_digest_only_and_has_a_fresh_salt() {
    runtime().block_on(async {
        let hasher = hasher();
        let digest = ClientPasswordDigest::from_password("correct horse");
        let first = hasher.hash(&digest).await.unwrap();
        let second = hasher.hash(&digest).await.unwrap();
        assert_ne!(first, second, "every hash has its own salt");
        assert!(
            first.as_str().starts_with("$argon2id$v=19$m=8,t=1,p=1$"),
            "{}",
            first.as_str()
        );
        for stored in [&first, &second] {
            assert!(hasher.verify(stored, &digest).await.unwrap());
            let wrong = ClientPasswordDigest::from_password("correct horse ");
            assert!(!hasher.verify(stored, &wrong).await.unwrap());
        }
        assert!(!hasher.verify_unknown(&digest).await.unwrap());
    });
}

#[test]
fn a_hash_keeps_its_own_parameters() {
    // A hash made with the recommended parameters verifies with a hasher configured differently: the PHC string
    // carries its parameters, so raising them later does not lock anyone out.
    let strong = CredentialHasher::new(HasherConfig::RECOMMENDED).unwrap();
    let digest = ClientPasswordDigest::from_password("long lived");
    let stored = strong.hash_blocking(&digest).unwrap();
    assert!(
        stored.as_str().starts_with("$argon2id$v=19$m=19456,t=2,p=1$"),
        "{}",
        stored.as_str()
    );
    assert!(hasher().verify_blocking(&stored, &digest).unwrap());
}

#[test]
fn only_well_formed_argon2id_hashes_are_read() {
    let digest = ClientPasswordDigest::from_password("x");
    let good = hasher().hash_blocking(&digest).unwrap();
    assert_eq!(PasswordHash::parse(good.as_str()), Ok(good.clone()));

    let argon2i = good.as_str().replacen("$argon2id$", "$argon2i$", 1);
    let no_output = good.as_str().rsplit_once('$').unwrap().0.to_owned();
    let reference_style = VECTORS[0].1; // the reference server stores the bare SHA-512 hex
    for bad in [argon2i.as_str(), no_output.as_str(), reference_style, "", "$argon2id$"] {
        assert_eq!(PasswordHash::parse(bad), Err(CredentialError::MalformedHash), "{bad:?}");
    }
}

#[test]
fn invalid_parameters_are_refused() {
    let base = HasherConfig::INSECURE_FAST;
    for config in [
        HasherConfig {
            max_concurrent: 0,
            ..base
        },
        HasherConfig { memory_kib: 1, ..base },
        HasherConfig { iterations: 0, ..base },
        HasherConfig { parallelism: 0, ..base },
    ] {
        assert!(
            matches!(CredentialHasher::new(config), Err(CredentialError::InvalidParams)),
            "{config:?}"
        );
    }
}

#[test]
fn secrets_stay_out_of_debug_output() {
    let digest = ClientPasswordDigest::from_password("test");
    assert_eq!(format!("{digest:?}"), "ClientPasswordDigest(..)");
    let stored = hasher().hash_blocking(&digest).unwrap();
    let shown = format!("{stored:?}");
    assert_eq!(shown, "PasswordHash($argon2id$v=19$m=8,t=1,p=1$..)");
}
