//! Codepages: the single-byte Windows code pages the client uses for text, and the client regions that select them.
//!
//! The client sends and expects text in the Windows code page of its region; the server works in UTF-8. Every byte
//! of these code pages decodes to a character, so decoding never fails. Encoding writes `?` for a character the code
//! page lacks.
//!
//! Source: reference server, channel encoding table (region to code page); the tables are those of the reference
//! server's runtime (`docs/spec/connection/protocol.md`, "Codepages").

use alloc::string::String;
use alloc::vec::Vec;

use crate::error::{DecodeError, DecodeErrorKind};
use crate::field::Field;
use crate::reader::Reader;
use crate::writer::Writer;

/// A single-byte Windows code page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Codepage {
    /// Central European: German, Polish, Italian and Czech clients.
    Windows1250,
    /// Cyrillic: Russian clients.
    Windows1251,
    /// Western European: English, French and Spanish clients.
    Windows1252,
    /// Turkish clients.
    Windows1254,
}

/// The byte written for a character the code page lacks.
const REPLACEMENT: u8 = b'?';

impl Codepage {
    /// The characters of bytes `0x80..=0xFF`; bytes below `0x80` are ASCII.
    const fn upper_half(self) -> &'static [char; 128] {
        match self {
            Self::Windows1250 => &WINDOWS_1250,
            Self::Windows1251 => &WINDOWS_1251,
            Self::Windows1252 => &WINDOWS_1252,
            Self::Windows1254 => &WINDOWS_1254,
        }
    }

    /// The character of one byte.
    #[must_use]
    pub const fn decode_byte(self, byte: u8) -> char {
        if byte < 0x80 {
            byte as char
        } else {
            self.upper_half()[(byte - 0x80) as usize]
        }
    }

    /// The byte of one character, or `None` when the code page lacks it.
    #[must_use]
    pub fn encode_char(self, c: char) -> Option<u8> {
        if c.is_ascii() {
            return u8::try_from(c).ok();
        }
        let index = self.upper_half().iter().position(|&known| known == c)?;
        u8::try_from(index).ok().map(|i| i | 0x80)
    }

    /// The text of `bytes`, borrowed when it is plain ASCII (the usual case) and decoded into `scratch` otherwise.
    ///
    /// `scratch` is cleared first when it is used; keep one per connection so decoding never allocates in steady
    /// state.
    pub fn decode<'b>(self, bytes: &'b [u8], scratch: &'b mut String) -> &'b str {
        if bytes.is_ascii()
            && let Ok(text) = core::str::from_utf8(bytes)
        {
            return text;
        }
        scratch.clear();
        self.decode_into(bytes, scratch);
        scratch
    }

    /// Appends the text of `bytes` to `out`.
    pub fn decode_into(self, bytes: &[u8], out: &mut String) {
        out.reserve(bytes.len());
        out.extend(bytes.iter().map(|&b| self.decode_byte(b)));
    }

    /// Appends `text` in this code page to `out`; a character the code page lacks becomes `?`.
    pub fn encode_into(self, text: &str, out: &mut Vec<u8>) {
        if text.is_ascii() {
            out.extend_from_slice(text.as_bytes());
            return;
        }
        out.reserve(text.len());
        out.extend(text.chars().map(|c| self.encode_char(c).unwrap_or(REPLACEMENT)));
    }
}

/// The client's region, as the server list and the launcher number it (`gf <region>`). It selects the code page.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
#[repr(u8)]
pub enum Region {
    /// English (`0`).
    English = 0,
    /// German (`1`).
    German = 1,
    /// French (`2`).
    French = 2,
    /// Italian (`3`).
    Italian = 3,
    /// Polish (`4`).
    Polish = 4,
    /// Spanish (`5`).
    Spanish = 5,
    /// Czech (`6`).
    Czech = 6,
    /// Russian (`7`).
    Russian = 7,
    /// Turkish (`8`).
    Turkish = 8,
}

impl Region {
    /// The region of its wire number, or `None` for a number no region has.
    #[must_use]
    pub const fn from_number(number: u8) -> Option<Self> {
        Some(match number {
            0 => Self::English,
            1 => Self::German,
            2 => Self::French,
            3 => Self::Italian,
            4 => Self::Polish,
            5 => Self::Spanish,
            6 => Self::Czech,
            7 => Self::Russian,
            8 => Self::Turkish,
            _ => return None,
        })
    }

    /// The wire number of the region.
    #[must_use]
    pub const fn number(self) -> u8 {
        self as u8
    }

    /// The code page of the region's clients.
    ///
    /// Source: reference server, channel encoding table. It has no entry for Russian; Windows-1251 is the Cyrillic
    /// code page and is an open question in the spec.
    #[must_use]
    pub const fn codepage(self) -> Codepage {
        match self {
            Self::English | Self::French | Self::Spanish => Codepage::Windows1252,
            Self::German | Self::Polish | Self::Italian | Self::Czech => Codepage::Windows1250,
            Self::Russian => Codepage::Windows1251,
            Self::Turkish => Codepage::Windows1254,
        }
    }
}

/// Its number; a number no region has is [`DecodeErrorKind::InvalidValue`].
impl Field<'_> for Region {
    fn encode(&self, w: &mut Writer<'_>) {
        w.push_u64(u64::from(self.number()));
    }

    fn decode(r: &mut Reader<'_>) -> Result<Self, DecodeError> {
        Self::from_number(u8::decode(r)?).ok_or(DecodeError::new(DecodeErrorKind::InvalidValue))
    }
}

/// Bytes `0x80..=0xFF` of code page 1250, as the reference server's runtime decodes them.
const WINDOWS_1250: [char; 128] = [
    '\u{20ac}', '\u{0081}', '\u{201a}', '\u{0083}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{0088}',
    '\u{2030}', '\u{0160}', '\u{2039}', '\u{015a}', '\u{0164}', '\u{017d}', '\u{0179}', '\u{0090}', '\u{2018}',
    '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{0098}', '\u{2122}', '\u{0161}',
    '\u{203a}', '\u{015b}', '\u{0165}', '\u{017e}', '\u{017a}', '\u{00a0}', '\u{02c7}', '\u{02d8}', '\u{0141}',
    '\u{00a4}', '\u{0104}', '\u{00a6}', '\u{00a7}', '\u{00a8}', '\u{00a9}', '\u{015e}', '\u{00ab}', '\u{00ac}',
    '\u{00ad}', '\u{00ae}', '\u{017b}', '\u{00b0}', '\u{00b1}', '\u{02db}', '\u{0142}', '\u{00b4}', '\u{00b5}',
    '\u{00b6}', '\u{00b7}', '\u{00b8}', '\u{0105}', '\u{015f}', '\u{00bb}', '\u{013d}', '\u{02dd}', '\u{013e}',
    '\u{017c}', '\u{0154}', '\u{00c1}', '\u{00c2}', '\u{0102}', '\u{00c4}', '\u{0139}', '\u{0106}', '\u{00c7}',
    '\u{010c}', '\u{00c9}', '\u{0118}', '\u{00cb}', '\u{011a}', '\u{00cd}', '\u{00ce}', '\u{010e}', '\u{0110}',
    '\u{0143}', '\u{0147}', '\u{00d3}', '\u{00d4}', '\u{0150}', '\u{00d6}', '\u{00d7}', '\u{0158}', '\u{016e}',
    '\u{00da}', '\u{0170}', '\u{00dc}', '\u{00dd}', '\u{0162}', '\u{00df}', '\u{0155}', '\u{00e1}', '\u{00e2}',
    '\u{0103}', '\u{00e4}', '\u{013a}', '\u{0107}', '\u{00e7}', '\u{010d}', '\u{00e9}', '\u{0119}', '\u{00eb}',
    '\u{011b}', '\u{00ed}', '\u{00ee}', '\u{010f}', '\u{0111}', '\u{0144}', '\u{0148}', '\u{00f3}', '\u{00f4}',
    '\u{0151}', '\u{00f6}', '\u{00f7}', '\u{0159}', '\u{016f}', '\u{00fa}', '\u{0171}', '\u{00fc}', '\u{00fd}',
    '\u{0163}', '\u{02d9}',
];

/// Bytes `0x80..=0xFF` of code page 1251, as the reference server's runtime decodes them.
const WINDOWS_1251: [char; 128] = [
    '\u{0402}', '\u{0403}', '\u{201a}', '\u{0453}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{20ac}',
    '\u{2030}', '\u{0409}', '\u{2039}', '\u{040a}', '\u{040c}', '\u{040b}', '\u{040f}', '\u{0452}', '\u{2018}',
    '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{0098}', '\u{2122}', '\u{0459}',
    '\u{203a}', '\u{045a}', '\u{045c}', '\u{045b}', '\u{045f}', '\u{00a0}', '\u{040e}', '\u{045e}', '\u{0408}',
    '\u{00a4}', '\u{0490}', '\u{00a6}', '\u{00a7}', '\u{0401}', '\u{00a9}', '\u{0404}', '\u{00ab}', '\u{00ac}',
    '\u{00ad}', '\u{00ae}', '\u{0407}', '\u{00b0}', '\u{00b1}', '\u{0406}', '\u{0456}', '\u{0491}', '\u{00b5}',
    '\u{00b6}', '\u{00b7}', '\u{0451}', '\u{2116}', '\u{0454}', '\u{00bb}', '\u{0458}', '\u{0405}', '\u{0455}',
    '\u{0457}', '\u{0410}', '\u{0411}', '\u{0412}', '\u{0413}', '\u{0414}', '\u{0415}', '\u{0416}', '\u{0417}',
    '\u{0418}', '\u{0419}', '\u{041a}', '\u{041b}', '\u{041c}', '\u{041d}', '\u{041e}', '\u{041f}', '\u{0420}',
    '\u{0421}', '\u{0422}', '\u{0423}', '\u{0424}', '\u{0425}', '\u{0426}', '\u{0427}', '\u{0428}', '\u{0429}',
    '\u{042a}', '\u{042b}', '\u{042c}', '\u{042d}', '\u{042e}', '\u{042f}', '\u{0430}', '\u{0431}', '\u{0432}',
    '\u{0433}', '\u{0434}', '\u{0435}', '\u{0436}', '\u{0437}', '\u{0438}', '\u{0439}', '\u{043a}', '\u{043b}',
    '\u{043c}', '\u{043d}', '\u{043e}', '\u{043f}', '\u{0440}', '\u{0441}', '\u{0442}', '\u{0443}', '\u{0444}',
    '\u{0445}', '\u{0446}', '\u{0447}', '\u{0448}', '\u{0449}', '\u{044a}', '\u{044b}', '\u{044c}', '\u{044d}',
    '\u{044e}', '\u{044f}',
];

/// Bytes `0x80..=0xFF` of code page 1252, as the reference server's runtime decodes them.
const WINDOWS_1252: [char; 128] = [
    '\u{20ac}', '\u{0081}', '\u{201a}', '\u{0192}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{02c6}',
    '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008d}', '\u{017d}', '\u{008f}', '\u{0090}', '\u{2018}',
    '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{02dc}', '\u{2122}', '\u{0161}',
    '\u{203a}', '\u{0153}', '\u{009d}', '\u{017e}', '\u{0178}', '\u{00a0}', '\u{00a1}', '\u{00a2}', '\u{00a3}',
    '\u{00a4}', '\u{00a5}', '\u{00a6}', '\u{00a7}', '\u{00a8}', '\u{00a9}', '\u{00aa}', '\u{00ab}', '\u{00ac}',
    '\u{00ad}', '\u{00ae}', '\u{00af}', '\u{00b0}', '\u{00b1}', '\u{00b2}', '\u{00b3}', '\u{00b4}', '\u{00b5}',
    '\u{00b6}', '\u{00b7}', '\u{00b8}', '\u{00b9}', '\u{00ba}', '\u{00bb}', '\u{00bc}', '\u{00bd}', '\u{00be}',
    '\u{00bf}', '\u{00c0}', '\u{00c1}', '\u{00c2}', '\u{00c3}', '\u{00c4}', '\u{00c5}', '\u{00c6}', '\u{00c7}',
    '\u{00c8}', '\u{00c9}', '\u{00ca}', '\u{00cb}', '\u{00cc}', '\u{00cd}', '\u{00ce}', '\u{00cf}', '\u{00d0}',
    '\u{00d1}', '\u{00d2}', '\u{00d3}', '\u{00d4}', '\u{00d5}', '\u{00d6}', '\u{00d7}', '\u{00d8}', '\u{00d9}',
    '\u{00da}', '\u{00db}', '\u{00dc}', '\u{00dd}', '\u{00de}', '\u{00df}', '\u{00e0}', '\u{00e1}', '\u{00e2}',
    '\u{00e3}', '\u{00e4}', '\u{00e5}', '\u{00e6}', '\u{00e7}', '\u{00e8}', '\u{00e9}', '\u{00ea}', '\u{00eb}',
    '\u{00ec}', '\u{00ed}', '\u{00ee}', '\u{00ef}', '\u{00f0}', '\u{00f1}', '\u{00f2}', '\u{00f3}', '\u{00f4}',
    '\u{00f5}', '\u{00f6}', '\u{00f7}', '\u{00f8}', '\u{00f9}', '\u{00fa}', '\u{00fb}', '\u{00fc}', '\u{00fd}',
    '\u{00fe}', '\u{00ff}',
];

/// Bytes `0x80..=0xFF` of code page 1254, as the reference server's runtime decodes them.
const WINDOWS_1254: [char; 128] = [
    '\u{20ac}', '\u{0081}', '\u{201a}', '\u{0192}', '\u{201e}', '\u{2026}', '\u{2020}', '\u{2021}', '\u{02c6}',
    '\u{2030}', '\u{0160}', '\u{2039}', '\u{0152}', '\u{008d}', '\u{008e}', '\u{008f}', '\u{0090}', '\u{2018}',
    '\u{2019}', '\u{201c}', '\u{201d}', '\u{2022}', '\u{2013}', '\u{2014}', '\u{02dc}', '\u{2122}', '\u{0161}',
    '\u{203a}', '\u{0153}', '\u{009d}', '\u{009e}', '\u{0178}', '\u{00a0}', '\u{00a1}', '\u{00a2}', '\u{00a3}',
    '\u{00a4}', '\u{00a5}', '\u{00a6}', '\u{00a7}', '\u{00a8}', '\u{00a9}', '\u{00aa}', '\u{00ab}', '\u{00ac}',
    '\u{00ad}', '\u{00ae}', '\u{00af}', '\u{00b0}', '\u{00b1}', '\u{00b2}', '\u{00b3}', '\u{00b4}', '\u{00b5}',
    '\u{00b6}', '\u{00b7}', '\u{00b8}', '\u{00b9}', '\u{00ba}', '\u{00bb}', '\u{00bc}', '\u{00bd}', '\u{00be}',
    '\u{00bf}', '\u{00c0}', '\u{00c1}', '\u{00c2}', '\u{00c3}', '\u{00c4}', '\u{00c5}', '\u{00c6}', '\u{00c7}',
    '\u{00c8}', '\u{00c9}', '\u{00ca}', '\u{00cb}', '\u{00cc}', '\u{00cd}', '\u{00ce}', '\u{00cf}', '\u{011e}',
    '\u{00d1}', '\u{00d2}', '\u{00d3}', '\u{00d4}', '\u{00d5}', '\u{00d6}', '\u{00d7}', '\u{00d8}', '\u{00d9}',
    '\u{00da}', '\u{00db}', '\u{00dc}', '\u{0130}', '\u{015e}', '\u{00df}', '\u{00e0}', '\u{00e1}', '\u{00e2}',
    '\u{00e3}', '\u{00e4}', '\u{00e5}', '\u{00e6}', '\u{00e7}', '\u{00e8}', '\u{00e9}', '\u{00ea}', '\u{00eb}',
    '\u{00ec}', '\u{00ed}', '\u{00ee}', '\u{00ef}', '\u{011f}', '\u{00f1}', '\u{00f2}', '\u{00f3}', '\u{00f4}',
    '\u{00f5}', '\u{00f6}', '\u{00f7}', '\u{00f8}', '\u{00f9}', '\u{00fa}', '\u{00fb}', '\u{00fc}', '\u{0131}',
    '\u{015f}', '\u{00ff}',
];
