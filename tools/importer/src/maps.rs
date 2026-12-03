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

/// The grids an archive holds, as files to write: the valid ones, and the entries skipped with their reason.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Grids {
    /// `(client map, grid file bytes)`, in table order.
    pub grids: Vec<(u16, Vec<u8>)>,
    /// `(entry ID, why)`, in table order.
    pub skipped: Vec<(i32, Skip)>,
}

/// Reads every grid of an `NStcData.NOS` archive. An entry that is not a valid grid is skipped, not fatal: the
/// user's client decides what it holds.
///
/// # Errors
///
/// [`ArchiveError`] when the file is not an archive at all.
pub fn grids(archive: &[u8]) -> Result<Grids, ArchiveError> {
    let archive = Archive::parse(archive)?;
    let mut out = Grids::default();
    for (id, payload) in archive.entries() {
        let Ok(map) = u16::try_from(id) else {
            out.skipped.push((id, Skip::NotAMapNumber));
            continue;
        };
        match payload
            .map_err(Skip::Entry)
            .and_then(|bytes| match Grid::parse(&bytes) {
                Ok(_) => Ok(bytes),
                Err(error) => Err(Skip::Grid(error)),
            }) {
            Ok(bytes) => out.grids.push((map, bytes)),
            Err(skip) => out.skipped.push((id, skip)),
        }
    }
    Ok(out)
}

/// Where the grid of a client map goes in a content directory.
#[must_use]
pub fn grid_path(content: &Path, client_map: u16) -> PathBuf {
    content
        .join(GRIDS_FOLDER)
        .join(format!("{client_map}.{GRID_EXTENSION}"))
}
