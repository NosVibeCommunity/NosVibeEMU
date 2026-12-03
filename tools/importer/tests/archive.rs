//! The client's `NT Data` archives and the grids of `NStcData.NOS` (`docs/spec/world/maps.md` §2), on archives built
//! here.

use crate::support::{Entry, archive, first_record, grid};
use content::GridError;
use importer::archive::{Archive, ArchiveError, EntryError, MAX_ENTRIES};
use importer::maps::{self, Skip};

fn entries(bytes: &[u8]) -> Vec<(i32, Result<Vec<u8>, EntryError>)> {
    Archive::parse(bytes).unwrap().entries().collect()
}

#[test]
fn entries_are_read_stored_or_packed_in_table_order() {
    let bytes = archive(&[
        Entry {
            id: 5,
            payload: b"plain",
            packed: false,
        },
        Entry {
            id: -7,
            payload: b"packed bytes packed bytes",
            packed: true,
        },
        Entry {
            id: 2,
            payload: b"",
            packed: true,
        },
    ]);
    assert_eq!(
        entries(&bytes),
        [
            (5, Ok(b"plain".to_vec())),
            (-7, Ok(b"packed bytes packed bytes".to_vec())),
            (2, Ok(Vec::new()))
        ]
    );
}

/// Client notes, map archives: the client's lookup finds the first row with an ID.
#[test]
fn of_two_rows_with_one_id_the_first_is_the_entry() {
    let bytes = archive(&[
        Entry {
            id: 1,
            payload: b"first",
            packed: false,
        },
        Entry {
            id: 1,
            payload: b"second",
            packed: true,
        },
    ]);
    let archive = Archive::parse(&bytes).unwrap();
    assert_eq!(archive.len(), 1);
    assert_eq!(archive.entries().collect::<Vec<_>>(), [(1, Ok(b"first".to_vec()))]);
}

#[test]
fn a_file_that_is_not_an_archive_is_refused() {
    assert_eq!(Archive::parse(b"").unwrap_err(), ArchiveError::NotAnArchive);
    assert_eq!(Archive::parse(&[b'x'; 0x40]).unwrap_err(), ArchiveError::NotAnArchive);
    let mut bytes = archive(&[Entry {
        id: 1,
        payload: b"x",
        packed: false,
    }]);
    bytes[0x10..0x14].copy_from_slice(&(-1i32).to_le_bytes());
    assert_eq!(Archive::parse(&bytes).unwrap_err(), ArchiveError::BadCount(-1));
    let too_many = i32::try_from(MAX_ENTRIES + 1).unwrap();
    bytes[0x10..0x14].copy_from_slice(&too_many.to_le_bytes());
    assert_eq!(Archive::parse(&bytes).unwrap_err(), ArchiveError::BadCount(too_many));
    // Two rows announced, one there.
    let mut cut = archive(&[]);
    cut[0x10..0x14].copy_from_slice(&2i32.to_le_bytes());
    cut.extend_from_slice(&[0; 8]);
    assert_eq!(Archive::parse(&cut).unwrap_err(), ArchiveError::TableCut);
}

#[test]
fn a_broken_record_spoils_its_entry_only() {
    let good = Entry {
        id: 9,
        payload: b"good",
        packed: false,
    };
    // Cut inside the last record's bytes.
    let mut bytes = archive(&[
        good,
        Entry {
            id: 1,
            payload: b"some bytes",
            packed: false,
        },
    ]);
    bytes.truncate(bytes.len() - 2);
    assert_eq!(entries(&bytes), [(9, Ok(b"good".to_vec())), (1, Err(EntryError::Cut))]);

    // A record offset past the end of the file.
    let mut bytes = archive(&[Entry {
        id: 1,
        payload: b"x",
        packed: false,
    }]);
    bytes[0x19..0x1D].copy_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(entries(&bytes), [(1, Err(EntryError::Cut))]);

    // A stored size beyond any payload.
    let mut bytes = archive(&[Entry {
        id: 1,
        payload: b"x",
        packed: false,
    }]);
    let record = first_record(1);
    bytes[record + 8..record + 12].copy_from_slice(&i32::MAX.to_le_bytes());
    assert_eq!(entries(&bytes), [(1, Err(EntryError::TooLarge))]);
}

#[test]
fn a_packed_entry_must_unpack_to_its_recorded_size() {
    let record = first_record(1);
    let packed = || {
        archive(&[Entry {
            id: 1,
            payload: b"twelve bytes",
            packed: true,
        }])
    };

    let mut more = packed();
    more[record + 4..record + 8].copy_from_slice(&11u32.to_le_bytes());
    assert_eq!(
        entries(&more),
        [(
            1,
            Err(EntryError::SizeMismatch {
                expected: 11,
                found: 12
            })
        )]
    );

    let mut fewer = packed();
    fewer[record + 4..record + 8].copy_from_slice(&13u32.to_le_bytes());
    assert_eq!(
        entries(&fewer),
        [(
            1,
            Err(EntryError::SizeMismatch {
                expected: 13,
                found: 12
            })
        )]
    );

    let mut broken = packed();
    // The first byte of the zlib stream: a compression method that is not deflate.
    broken[record + 13] = 0x0F;
    assert_eq!(entries(&broken), [(1, Err(EntryError::Inflate))]);
}

/// Each grid of `NStcData.NOS` is written as is; an entry that is not a grid, or not numbered as a map, is skipped
/// and listed.
#[test]
fn the_grids_of_an_archive_are_its_valid_map_entries() {
    let room = grid("###\n#.#\n###");
    let field = grid("....\n.##.");
    let bytes = archive(&[
        Entry {
            id: 1,
            payload: &room,
            packed: true,
        },
        Entry {
            id: 2,
            payload: b"\x02\x00\x02\x00\x00",
            packed: false,
        },
        Entry {
            id: -3,
            payload: &room,
            packed: false,
        },
        Entry {
            id: 65_536,
            payload: &room,
            packed: false,
        },
        Entry {
            id: 65_535,
            payload: &field,
            packed: false,
        },
    ]);
    let found = maps::grids(&bytes).unwrap();
    assert_eq!(found.grids, [(1, room), (65_535, field)]);
    assert_eq!(
        found.skipped,
        [
            (
                2,
                Skip::Grid(GridError::WrongLength {
                    width: 2,
                    height: 2,
                    cells: 1
                })
            ),
            (-3, Skip::NotAMapNumber),
            (65_536, Skip::NotAMapNumber),
        ]
    );
    assert_eq!(maps::grids(b"not an archive").unwrap_err(), ArchiveError::NotAnArchive);
}
