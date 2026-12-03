//! The client's binary archives (`NT Data`), such as `NStcData.NOS` (`docs/spec/world/maps.md` §2).
//!
//! ```text
//! 0x00  "NT Data" and a version text, 16 bytes
//! 0x10  i32 LE   entry count
//! 0x14  u8       set when the client may index the table directly by ID
//! 0x15  count × (i32 LE ID, i32 LE offset of the record)
//! at an offset, a record:
//!       i32 LE   (a tag, not read)
//!       i32 LE   unpacked size
//!       i32 LE   stored size
//!       u8       0 = stored as is, else zlib
//!       stored bytes
//! ```
//!
//! Source: the client reverse engineering notes kept with the reference server (map archives: the archive file's
//! constructor and its readers), and the archive reader of its map tools. Two rows with one ID: the first is the
//! entry, as the client's lookup finds it.

use core::fmt;

/// The magic text an archive starts with.
const MAGIC: &[u8] = b"NT Data";
/// The bytes before the table.
const HEADER_LEN: usize = 0x15;
/// The bytes of a table row.
const ROW_LEN: usize = 8;
/// The bytes of a record's header.
const RECORD_HEADER_LEN: usize = 13;
/// More entries than any archive of the client holds: a count above it is not an archive.
pub const MAX_ENTRIES: usize = 1 << 20;
/// More than any entry of the client unpacks to: a larger record is refused.
pub const MAX_PAYLOAD: usize = 64 << 20;

/// Why bytes are not an archive.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ArchiveError {
    /// No `NT Data` header.
    NotAnArchive,
    /// The entry count is negative or above [`MAX_ENTRIES`].
    BadCount(i32),
    /// The file ends inside the table.
    TableCut,
}

impl fmt::Display for ArchiveError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAnArchive => f.write_str("not a client archive (no \"NT Data\" header)"),
            Self::BadCount(count) => write!(f, "an entry count of {count} (at most {MAX_ENTRIES})"),
            Self::TableCut => f.write_str("the file ends inside the entry table"),
        }
    }
}

impl std::error::Error for ArchiveError {}

/// Why one entry cannot be read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntryError {
    /// The record is not inside the file, or ends after it.
    Cut,
    /// A size is negative or above [`MAX_PAYLOAD`].
    TooLarge,
    /// The zlib stream is broken.
    Inflate,
    /// The unpacked bytes are not the size the record says.
    SizeMismatch {
        /// The size the record says.
        expected: usize,
        /// The size unpacked.
        found: usize,
    },
}

impl fmt::Display for EntryError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Cut => f.write_str("its record is cut short or outside the file"),
            Self::TooLarge => write!(f, "its record is larger than {MAX_PAYLOAD} bytes"),
            Self::Inflate => f.write_str("its zlib stream is broken"),
            Self::SizeMismatch { expected, found } => {
                write!(f, "it unpacks to {found} bytes; its record says {expected}")
            }
        }
    }
}

impl std::error::Error for EntryError {}

/// An archive read in memory: its table, and its records read on demand.
#[derive(Debug)]
pub struct Archive<'a> {
    bytes: &'a [u8],
    /// The entries, in table order, each ID once (the first row with it): the ID and the record's offset.
    rows: Vec<(i32, i32)>,
}

impl<'a> Archive<'a> {
    /// Reads the header and the table.
    ///
    /// # Errors
    ///
    /// [`ArchiveError`] when the header or the table is not an archive's.
    pub fn parse(bytes: &'a [u8]) -> Result<Self, ArchiveError> {
        let header = bytes.get(..HEADER_LEN).ok_or(ArchiveError::NotAnArchive)?;
        if !header.starts_with(MAGIC) {
            return Err(ArchiveError::NotAnArchive);
        }
        let count = i32_at(header, 0x10).ok_or(ArchiveError::NotAnArchive)?;
        let entries = usize::try_from(count)
            .ok()
            .filter(|&entries| entries <= MAX_ENTRIES)
            .ok_or(ArchiveError::BadCount(count))?;
        // At most `MAX_ENTRIES` rows: the table's end does not overflow.
        let table = bytes
            .get(HEADER_LEN..HEADER_LEN + entries * ROW_LEN)
            .ok_or(ArchiveError::TableCut)?;
        let mut rows: Vec<(i32, i32)> = Vec::with_capacity(entries);
        let mut seen = std::collections::BTreeSet::new();
        for row in table.as_chunks::<ROW_LEN>().0 {
            let [i0, i1, i2, i3, o0, o1, o2, o3] = *row;
            let (id, offset) = (
                i32::from_le_bytes([i0, i1, i2, i3]),
                i32::from_le_bytes([o0, o1, o2, o3]),
            );
            if seen.insert(id) {
                rows.push((id, offset));
            }
        }
        Ok(Self { bytes, rows })
    }

    /// How many entries (each ID once).
    #[must_use]
    pub fn len(&self) -> usize {
        self.rows.len()
    }

    /// Whether it has no entry.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.rows.is_empty()
    }

    /// Every entry in table order, each ID once. Nothing is read from a record until asked
    /// ([`Entry::record`]), so a caller skips the entries it does not want without unpacking them.
    pub fn entries(&self) -> impl ExactSizeIterator<Item = Entry<'a>> + '_ {
        let bytes = self.bytes;
        self.rows.iter().map(move |&(id, offset)| Entry { bytes, id, offset })
    }
}

/// One entry of an archive: its ID and where its record is. Reading the record's header ([`Entry::record`]) and
/// unpacking it ([`Record::unpack`]) are separate steps, so a caller can bound what unpacking costs before it starts.
#[derive(Clone, Copy, Debug)]
pub struct Entry<'a> {
    bytes: &'a [u8],
    id: i32,
    /// The record's offset, an `i32` as the format gives it: a negative one is outside the file.
    offset: i32,
}

impl<'a> Entry<'a> {
    /// Its ID.
    #[must_use]
    pub const fn id(&self) -> i32 {
        self.id
    }

    /// The record's header and bytes, not unpacked yet.
    ///
    /// # Errors
    ///
    /// [`EntryError::Cut`] or [`EntryError::TooLarge`] when the record is not inside the file or a size is out of
    /// bounds.
    pub fn record(&self) -> Result<Record<'a>, EntryError> {
        let start = usize::try_from(self.offset).map_err(|_| EntryError::Cut)?;
        let body_start = start.checked_add(RECORD_HEADER_LEN).ok_or(EntryError::Cut)?;
        let header = self.bytes.get(start..body_start).ok_or(EntryError::Cut)?;
        let size = |at| {
            i32_at(header, at)
                .and_then(|size| usize::try_from(size).ok())
                .filter(|&size| size <= MAX_PAYLOAD)
                .ok_or(EntryError::TooLarge)
        };
        let (unpacked, stored) = (size(4)?, size(8)?);
        let packed = header.get(12).is_some_and(|&flag| flag != 0);
        let body_end = body_start.checked_add(stored).ok_or(EntryError::Cut)?;
        let data = self.bytes.get(body_start..body_end).ok_or(EntryError::Cut)?;
        Ok(Record { data, unpacked, packed })
    }

    /// Its payload, unpacked: [`Entry::record`], then [`Record::unpack`].
    ///
    /// # Errors
    ///
    /// [`EntryError`] when the record cannot be read.
    pub fn unpack(&self) -> Result<Vec<u8>, EntryError> {
        self.record()?.unpack()
    }
}

/// A record whose header was read and whose bytes are inside the file, not unpacked yet.
#[derive(Clone, Copy, Debug)]
pub struct Record<'a> {
    data: &'a [u8],
    /// The unpacked size its header gives, at most [`MAX_PAYLOAD`].
    unpacked: usize,
    packed: bool,
}

impl Record<'_> {
    /// The most bytes [`Record::unpack`] produces, whether it succeeds or not, give or take one byte (a stream that
    /// unpacks to more than its header says is stopped one byte past it): the stored bytes when they are stored as
    /// is, else the unpacked size its header gives. At most [`MAX_PAYLOAD`].
    #[must_use]
    pub const fn size(&self) -> usize {
        if self.packed { self.unpacked } else { self.data.len() }
    }

    /// What unpacking it costs against an import's total, whether it succeeds or not: the stored bytes it reads (a
    /// stream may hold far more than it unpacks to) plus the most it writes ([`Record::size`]). At most twice
    /// [`MAX_PAYLOAD`].
    #[must_use]
    pub const fn cost(&self) -> usize {
        self.data.len() + self.size()
    }

    /// The payload, unpacked.
    ///
    /// # Errors
    ///
    /// [`EntryError::Inflate`] when the zlib stream is broken; [`EntryError::SizeMismatch`] when it does not unpack to
    /// the size the header gives.
    pub fn unpack(&self) -> Result<Vec<u8>, EntryError> {
        if !self.packed {
            return Ok(self.data.to_vec());
        }
        let unpacked = self.unpacked;
        // One byte more than the record says, so that a stream unpacking to more is told apart from an exact one.
        let payload =
            miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(self.data, unpacked + 1).map_err(|error| {
                match error.status {
                    miniz_oxide::inflate::TINFLStatus::HasMoreOutput => EntryError::SizeMismatch {
                        expected: unpacked,
                        found: error.output.len(),
                    },
                    _ => EntryError::Inflate,
                }
            })?;
        if payload.len() != unpacked {
            return Err(EntryError::SizeMismatch {
                expected: unpacked,
                found: payload.len(),
            });
        }
        Ok(payload)
    }
}

fn i32_at(bytes: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(bytes.get(at..at + 4)?.try_into().ok()?))
}
