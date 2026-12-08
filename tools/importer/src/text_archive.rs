//! The client's text archives (`NSgtdData.NOS`, `NSlangData_<LANG>.NOS`, `NScliData_<LANG>.NOS`) and the compact text
//! encoding of their packed records (`docs/spec/content/import.md` §1).
//!
//! ```text
//! i32 LE   record count
//! count × {
//!   i32 LE  ID
//!   i32 LE  name length, then the name (ASCII: `Item.dat`, `_code_uk_Item.txt`, `conststring.dat`)
//!   i32 LE  1 when the payload is packed text, 0 when it is stored as is
//!   i32 LE  payload length, then the payload
//! }
//! 12 bytes, when present: a date (f64) and the marker EE 3E 32 01 (not read)
//! ```
//!
//! A packed payload is a run of rows: a control byte `0xFF` ends a row; a control byte with the high bit set is
//! followed by `(n + 1) / 2` bytes holding `n` characters of `" -.0123456789"` and the row end, two per byte (high
//! nibble first; nibble 0 and 15 hold nothing); another control byte `n` is followed by `n` bytes, each XOR `0x33`.
//! Checked on the owner's client: every packed record decodes to the full length of its payload, and with each row
//! ended by `\r` ([`TextRecord::unpacked`]) to the very bytes of the client's unpacked files in `data/client/`.
//!
//! The importer reads the client's files unpacked (`data/client/`); this reader is only for `importer unpack`.

use core::fmt;

/// More records than any text archive of the client holds (`NSgtdData.NOS` has 38).
pub const MAX_RECORDS: usize = 1 << 16;

/// The characters of a packed nibble; 0 and 15 hold nothing.
const NIBBLE: [u8; 16] = [
    0, b' ', b'-', b'.', b'0', b'1', b'2', b'3', b'4', b'5', b'6', b'7', b'8', b'9', b'\n', 0,
];

/// The control byte that ends a row.
const ROW_END: u8 = 0xFF;

/// Why bytes are not a text archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TextArchiveError {
    /// The record count is negative or above [`MAX_RECORDS`].
    BadCount(i32),
    /// A length is negative.
    BadLength {
        /// Where the length is.
        at: usize,
    },
    /// The file ends inside a record.
    Cut {
        /// Where the record that is cut starts.
        at: usize,
    },
}

impl fmt::Display for TextArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::BadCount(count) => write!(f, "a record count of {count} (at most {MAX_RECORDS})"),
            Self::BadLength { at } => write!(f, "a negative length at byte {at}"),
            Self::Cut { at } => write!(f, "the file ends inside the record at byte {at}"),
        }
    }
}

impl std::error::Error for TextArchiveError {}

/// Why a packed payload cannot be decoded.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DatError {
    /// Where the run that is cut starts.
    pub at: usize,
}

impl fmt::Display for DatError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "the packed text ends inside the run at byte {}", self.at)
    }
}

impl std::error::Error for DatError {}

/// A text archive read in memory.
#[derive(Debug)]
pub struct TextArchive<'a> {
    records: Vec<TextRecord<'a>>,
}

/// One record of a text archive.
#[derive(Clone, Copy, Debug)]
pub struct TextRecord<'a> {
    /// Its ID.
    pub id: i32,
    /// Its name, as stored.
    pub name: &'a [u8],
    /// Whether its payload is packed text.
    pub packed: bool,
    /// Its payload, as stored.
    pub payload: &'a [u8],
}

impl<'a> TextArchive<'a> {
    /// Reads the records.
    ///
    /// # Errors
    ///
    /// [`TextArchiveError`] when the bytes are not a text archive.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, TextArchiveError> {
        let count = i32_at(bytes, 0).ok_or(TextArchiveError::Cut { at: 0 })?;
        let count = usize::try_from(count)
            .ok()
            .filter(|&count| count <= MAX_RECORDS)
            .ok_or(TextArchiveError::BadCount(count))?;
        let mut records = Vec::with_capacity(count);
        let mut at = 4;
        for _ in 0..count {
            let start = at;
            let cut = TextArchiveError::Cut { at: start };
            let id = i32_at(bytes, at).ok_or(cut)?;
            let (name, next) = counted(bytes, at + 4).ok_or(cut)??;
            let packed = i32_at(bytes, next).ok_or(cut)? != 0;
            let (payload, next) = counted(bytes, next + 4).ok_or(cut)??;
            records.push(TextRecord {
                id,
                name,
                packed,
                payload,
            });
            at = next;
        }
        Ok(Self { records })
    }

    /// Every record, in file order.
    #[must_use]
    pub fn records(&self) -> &[TextRecord<'a>] {
        &self.records
    }

    /// The first record of a name, compared without ASCII case.
    #[must_use]
    pub fn find(&self, name: &str) -> Option<&TextRecord<'a>> {
        self.records
            .iter()
            .find(|record| record.name.eq_ignore_ascii_case(name.as_bytes()))
    }
}

impl TextRecord<'_> {
    /// Its name as text (Latin-1: the names are ASCII).
    #[must_use]
    pub fn name(&self) -> String {
        self.name.iter().map(|&byte| char::from(byte)).collect()
    }

    /// Its bytes as the client's unpacked files hold them: packed text decoded with each row ended by `\r`, a stored
    /// payload as it is (`importer unpack`).
    ///
    /// # Errors
    ///
    /// [`DatError`] when packed text is cut.
    pub fn unpacked(&self) -> Result<Vec<u8>, DatError> {
        if self.packed {
            decode_ending(self.payload, b'\r')
        } else {
            Ok(self.payload.to_vec())
        }
    }
}

/// Decodes packed text into rows, each ending in `\n`.
///
/// # Errors
///
/// [`DatError`] when a run is cut.
pub fn decode(data: &[u8]) -> Result<Vec<u8>, DatError> {
    decode_ending(data, b'\n')
}

/// Decodes packed text into rows, each ending in `row_end` (a byte of the text itself is kept as it is).
///
/// # Errors
///
/// [`DatError`] when a run is cut.
pub fn decode_ending(data: &[u8], row_end: u8) -> Result<Vec<u8>, DatError> {
    let mut out = Vec::with_capacity(data.len() * 2);
    let mut at = 0;
    while let Some(&control) = data.get(at) {
        let start = at;
        at += 1;
        if control == ROW_END {
            out.push(row_end);
            continue;
        }
        let count = usize::from(control & 0x7F);
        if control & 0x80 == 0 {
            let run = data.get(at..at + count).ok_or(DatError { at: start })?;
            out.extend(run.iter().map(|byte| byte ^ 0x33));
            at += count;
            continue;
        }
        let run = data.get(at..at + count.div_ceil(2)).ok_or(DatError { at: start })?;
        for (index, &pair) in run.iter().enumerate() {
            let nibble = |at: u8| match NIBBLE[usize::from(at)] {
                b'\n' => row_end,
                other => other,
            };
            let [high, low] = [nibble(pair >> 4), nibble(pair & 0x0F)];
            if high != 0 {
                out.push(high);
            }
            // The low nibble of the last byte of an odd run is padding.
            if low != 0 && index * 2 + 1 < count {
                out.push(low);
            }
        }
        at += run.len();
    }
    Ok(out)
}

/// Encodes rows (each ending in `\n`; a last row without one is ended) as plain runs, the form the client's tools
/// write: [`decode`] reads it back.
#[must_use]
pub fn encode(rows: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(rows.len() + rows.len() / 64 + 2);
    let body = rows.strip_suffix(b"\n").unwrap_or(rows);
    if rows.is_empty() {
        return out;
    }
    for row in body.split(|&byte| byte == b'\n') {
        for run in row.chunks(0x7F) {
            out.push(u8::try_from(run.len()).unwrap_or(0x7F));
            out.extend(run.iter().map(|byte| byte ^ 0x33));
        }
        out.push(ROW_END);
    }
    out
}

fn i32_at(bytes: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(bytes.get(at..at.checked_add(4)?)?.try_into().ok()?))
}

/// A length-prefixed byte string at `at`, and the offset after it; `None` when cut, `Some(Err)` when the length is
/// negative.
fn counted(bytes: &[u8], at: usize) -> Option<Result<(&[u8], usize), TextArchiveError>> {
    let length = i32_at(bytes, at)?;
    let Ok(length) = usize::try_from(length) else {
        return Some(Err(TextArchiveError::BadLength { at }));
    };
    let start = at + 4;
    let end = start.checked_add(length)?;
    Some(Ok((bytes.get(start..end)?, end)))
}
