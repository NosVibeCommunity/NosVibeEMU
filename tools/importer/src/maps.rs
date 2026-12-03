//! `importer maps`: the grids of the user's `NStcData.NOS`, one file per client map, into a content directory.

use crate::archive::{Archive, ArchiveError, EntryError};
use content::{GRID_EXTENSION, GRIDS_FOLDER, Grid, GridError};
use core::fmt;
use std::path::{Path, PathBuf};

/// Why an entry of the archive was not written.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Skip {
    /// Its ID is not a map number (`0..=65535`).
    NotAMapNumber,
    /// Its record cannot be read.
    Entry(EntryError),
    /// Its payload is not a grid.
    Grid(GridError),
}

impl fmt::Display for Skip {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAMapNumber => f.write_str("its ID is not a map number (0 to 65535)"),
            Self::Entry(error) => error.fmt(f),
            Self::Grid(error) => error.fmt(f),
        }
    }
}

/// What an import did: how many grids it wrote, and the entries it skipped with their reason.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Report {
    /// The grids handed to the writer.
    pub written: usize,
    /// `(entry ID, why)`, in table order.
    pub skipped: Vec<(i32, Skip)>,
}

/// Why an import stopped.
#[derive(Debug, PartialEq, Eq)]
pub enum ImportError<E> {
    /// The file is not an archive at all.
    Archive(ArchiveError),
    /// Unpacking the entries reads and writes more than `most` bytes in all: no client's map archive costs that much
    /// (many rows can share one record, small and highly compressible, or large and unpacking to little). What came
    /// before was written.
    TooLarge {
        /// The bound.
        most: usize,
    },
    /// The writer failed; what came before was written.
    Write(E),
}

impl<E: fmt::Display> fmt::Display for ImportError<E> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Archive(error) => error.fmt(f),
            Self::TooLarge { most } => write!(
                f,
                "unpacking its entries reads and writes more than {most} bytes in all"
            ),
            Self::Write(error) => error.fmt(f),
        }
    }
}

impl<E: fmt::Debug + fmt::Display> std::error::Error for ImportError<E> {}

/// The most bytes unpacking the entries of an archive may read and write in all, each entry charged every time it is
/// unpacked ([`Record::cost`](crate::archive::Record::cost): its stored bytes and its header's size, before unpacking,
/// whether that succeeds or not): several times the client's whole map archive.
pub const MAX_TOTAL_UNPACKING: usize = 1 << 30;

/// Reads every grid of an `NStcData.NOS` archive and hands each to `write` as it is unpacked, in table order, so at
/// most one entry's bytes are held at a time. An entry that is not a valid grid is skipped, not fatal: the user's
/// client decides what it holds.
///
/// # Errors
///
/// [`ImportError`] when the file is not an archive, unpacking it costs more than [`MAX_TOTAL_UNPACKING`], or `write`
/// fails.
pub fn import<E>(archive: &[u8], write: impl FnMut(u16, &[u8]) -> Result<(), E>) -> Result<Report, ImportError<E>> {
    import_within(archive, MAX_TOTAL_UNPACKING, write)
}

/// [`import`] with another bound than [`MAX_TOTAL_UNPACKING`] on the bytes unpacking reads and writes in all.
///
/// # Errors
///
/// As [`import`], with `most` as the bound.
pub fn import_within<E>(
    archive: &[u8],
    most: usize,
    mut write: impl FnMut(u16, &[u8]) -> Result<(), E>,
) -> Result<Report, ImportError<E>> {
    let archive = Archive::parse(archive).map_err(ImportError::Archive)?;
    let mut report = Report::default();
    let mut spent: usize = 0;
    for entry in archive.entries() {
        let id = entry.id();
        // Filtered before anything is read: an entry that is no map is never unpacked.
        let Ok(map) = u16::try_from(id) else {
            report.skipped.push((id, Skip::NotAMapNumber));
            continue;
        };
        let record = match entry.record() {
            Ok(record) => record,
            Err(error) => {
                report.skipped.push((id, Skip::Entry(error)));
                continue;
            }
        };
        // Charged before it is unpacked, whether unpacking then succeeds or not, for the bytes it reads as well as
        // those it writes: many rows sharing one record that unpacks past its header's size, or one large stream that
        // unpacks to little, cost their share every time. One record costs at most twice `MAX_PAYLOAD`, so the work
        // past the bound is bounded too.
        spent = spent.saturating_add(record.cost());
        if spent > most {
            return Err(ImportError::TooLarge { most });
        }
        let bytes = match record.unpack() {
            Ok(bytes) => bytes,
            Err(error) => {
                report.skipped.push((id, Skip::Entry(error)));
                continue;
            }
        };
        match Grid::parse(&bytes) {
            Ok(_) => {
                write(map, &bytes).map_err(ImportError::Write)?;
                report.written += 1;
            }
            Err(error) => report.skipped.push((id, Skip::Grid(error))),
        }
    }
    Ok(report)
}

/// Where the grid of a client map goes in a content directory.
#[must_use]
pub fn grid_path(content: &Path, client_map: u16) -> PathBuf {
    content
        .join(GRIDS_FOLDER)
        .join(format!("{client_map}.{GRID_EXTENSION}"))
}
