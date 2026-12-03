//! Codepages. Source of the tables: the reference server's runtime, dumped byte by byte
//! (`docs/spec/connection/protocol.md`, "Codepages").

use proto::{Codepage, Region};

const ALL: [Codepage; 4] = [
    Codepage::Windows1250,
    Codepage::Windows1251,
    Codepage::Windows1252,
    Codepage::Windows1254,
];

#[test]
fn every_byte_decodes_and_encodes_back() {
    for codepage in ALL {
        for byte in 0..=u8::MAX {
            let c = codepage.decode_byte(byte);
            assert_eq!(
                codepage.encode_char(c),
                Some(byte),
                "{codepage:?} byte {byte:#04x} ({c:?})"
            );
        }
    }
}

#[test]
fn upper_halves_match_the_reference_runtime() {
    let cases = [
        (Codepage::Windows1250, 0x8A, 'Š'),
        (Codepage::Windows1250, 0xB9, 'ą'),
        (Codepage::Windows1250, 0x81, '\u{81}'),
        (Codepage::Windows1251, 0xC0, 'А'),
        (Codepage::Windows1251, 0x88, '€'),
        (Codepage::Windows1252, 0x80, '€'),
        (Codepage::Windows1252, 0x8D, '\u{8D}'),
        (Codepage::Windows1252, 0xFF, 'ÿ'),
        (Codepage::Windows1254, 0xD0, 'Ğ'),
        (Codepage::Windows1254, 0xFD, 'ı'),
    ];
    for (codepage, byte, c) in cases {
        assert_eq!(codepage.decode_byte(byte), c, "{codepage:?} {byte:#04x}");
    }
}

#[test]
fn a_character_the_codepage_lacks_becomes_a_question_mark() {
    let mut out = Vec::new();
    Codepage::Windows1252.encode_into("a中ą€", &mut out);
    // `ą` is not in 1252 (the reference runtime would write a best-fit `a`: an open question of the spec).
    assert_eq!(out, b"a??\x80");
}

#[test]
fn ascii_text_is_borrowed_and_other_text_is_decoded() {
    let mut scratch = String::new();
    let ascii = b"clist 0 name";
    let text = Codepage::Windows1250.decode(ascii, &mut scratch);
    assert_eq!(text.as_ptr(), ascii.as_ptr());

    let mut scratch = String::new();
    let text = Codepage::Windows1250.decode(b"Za\xBF\xF3\xB3\xE6", &mut scratch);
    assert_eq!(text, "Zażółć");
}

#[test]
fn regions_use_the_reference_servers_codepages() {
    let cases = [
        (0, Region::English, Codepage::Windows1252),
        (1, Region::German, Codepage::Windows1250),
        (2, Region::French, Codepage::Windows1252),
        (3, Region::Italian, Codepage::Windows1250),
        (4, Region::Polish, Codepage::Windows1250),
        (5, Region::Spanish, Codepage::Windows1252),
        (6, Region::Czech, Codepage::Windows1250),
        (7, Region::Russian, Codepage::Windows1251),
        (8, Region::Turkish, Codepage::Windows1254),
    ];
    for (number, region, codepage) in cases {
        assert_eq!(Region::from_number(number), Some(region));
        assert_eq!(region.number(), number);
        assert_eq!(region.codepage(), codepage, "{region:?}");
    }
    assert_eq!(Region::from_number(9), None);
}
