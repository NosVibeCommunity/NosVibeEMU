//! The client's `NT Data` archives and the grids of `NStcData.NOS` (`docs/spec/world/maps.md` §2), on archives built
//! here.

use crate::support::{Entry, archive, first_record, grid};
use content::GridError;
use importer::archive::{Archive, ArchiveError, EntryError, MAX_ENTRIES};
use importer::maps::{self, Skip};
use std::convert::Infallible;

fn entries(bytes: &[u8]) -> Vec<(i32, Result<Vec<u8>, EntryError>)> {
    Archive::parse(bytes)
        .unwrap()
        .entries()
        .map(|entry| (entry.id(), entry.unpack()))
        .collect()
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
    assert_eq!(Archive::parse(&bytes).unwrap().len(), 1);
    assert_eq!(entries(&bytes), [(1, Ok(b"first".to_vec()))]);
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
    let mut grids = Vec::new();
    let found = maps::import(&bytes, |map, grid| {
        grids.push((map, grid.to_vec()));
        Ok::<_, Infallible>(())
    })
    .unwrap();
    assert_eq!(grids, [(1, room), (65_535, field)]);
    assert_eq!(found.written, 2);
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
    assert_eq!(
        maps::import(b"not an archive", |_, _| Ok::<_, Infallible>(())).unwrap_err(),
        maps::ImportError::Archive(ArchiveError::NotAnArchive)
    );
}

/// The format gives record offsets as `i32 LE`: a negative one is outside the file.
#[test]
fn a_negative_record_offset_is_cut() {
    for offset in [-1i32, i32::MIN, -0x15] {
        let mut bytes = archive(&[Entry {
            id: 1,
            payload: b"x",
            packed: false,
        }]);
        bytes[0x19..0x1D].copy_from_slice(&offset.to_le_bytes());
        assert_eq!(entries(&bytes), [(1, Err(EntryError::Cut))], "{offset}");
    }
}

/// What unpacking the first entry's record costs against an import's total.
fn record_cost(bytes: &[u8]) -> usize {
    Archive::parse(bytes)
        .unwrap()
        .entries()
        .next()
        .unwrap()
        .record()
        .unwrap()
        .cost()
}

/// An archive of `rows` table rows that all point at one record holding `payload`, packed.
fn shared_record(rows: u16, payload: &[u8]) -> Vec<u8> {
    let ids: Vec<i32> = (0..rows).map(i32::from).collect();
    shared_record_of(&ids, payload, payload.len())
}

/// An archive whose rows `ids` all point at one record holding `payload`, packed, whose header says it unpacks to
/// `declared` bytes.
fn shared_record_of(ids: &[i32], payload: &[u8], declared: usize) -> Vec<u8> {
    let stored = miniz_oxide::deflate::compress_to_vec_zlib(payload, 9);
    shared_stream_of(ids, &stored, declared)
}

/// An archive whose rows `ids` all point at one packed record whose stored bytes are `stored` (a zlib stream) and
/// whose header says it unpacks to `declared` bytes.
fn shared_stream_of(ids: &[i32], stored: &[u8], declared: usize) -> Vec<u8> {
    let mut bytes = b"NT Data 10\0\0\0\0\0\0".to_vec();
    bytes.extend_from_slice(&i32::try_from(ids.len()).unwrap().to_le_bytes());
    bytes.push(0);
    let record = i32::try_from(first_record(ids.len())).unwrap();
    for &id in ids {
        bytes.extend_from_slice(&id.to_le_bytes());
        bytes.extend_from_slice(&record.to_le_bytes());
    }
    bytes.extend_from_slice(&0i32.to_le_bytes());
    bytes.extend_from_slice(&i32::try_from(declared).unwrap().to_le_bytes());
    bytes.extend_from_slice(&i32::try_from(stored.len()).unwrap().to_le_bytes());
    bytes.push(1);
    bytes.extend_from_slice(stored);
    bytes
}

/// Council round 1 of Phase 2: every grid was unpacked and kept before anything was written, so many rows sharing
/// one highly compressible record made a few-KiB archive allocate without bound. Each grid is handed to the writer as
/// it is unpacked, and what unpacking the archive costs is bounded in all.
#[test]
fn grids_are_written_as_they_are_unpacked_within_a_total() {
    let room = grid(&format!("{}\n", ".".repeat(1000)).repeat(4));
    let bytes = shared_record(100, &room);
    assert!(bytes.len() < 2_000, "{}", bytes.len());
    let cost = record_cost(&bytes);
    assert!(cost > room.len(), "{cost}");

    // Within the total: each written once, in table order, as it is unpacked.
    let mut written = Vec::new();
    let report = maps::import_within(&bytes, 100 * cost, |map, grid| {
        assert_eq!(grid, room.as_slice());
        written.push(map);
        Ok::<_, Infallible>(())
    })
    .unwrap();
    assert_eq!(written, (0..100).collect::<Vec<u16>>());
    assert_eq!(report.written, 100);
    assert!(report.skipped.is_empty());

    // Past the total: the import stops there, after writing what came before.
    let mut written = 0;
    let stopped = maps::import_within(&bytes, 10 * cost + 1, |_, _| {
        written += 1;
        Ok::<_, Infallible>(())
    });
    assert_eq!(
        stopped.unwrap_err(),
        maps::ImportError::TooLarge { most: 10 * cost + 1 }
    );
    assert_eq!(written, 10);
}

/// Council round 2 of Phase 2: every record was unpacked before its ID was checked, and an entry that failed to unpack
/// (one that unpacks past its header's size is unpacked up to 64 MiB and one byte first) was not counted against the
/// total, so rows that are no map, or rows sharing one record that unpacks too far, unpacked without bound. An entry
/// that is no map is never unpacked, and every unpacking is charged before it starts, whatever its outcome.
#[test]
fn rows_that_are_no_map_or_unpack_too_far_stop_at_the_total() {
    const MIB: usize = 1 << 20;
    // Unpacks to 2 MiB; its header says 1 MiB.
    let zeros = vec![0; 2 * MIB];

    // Rows that are no map number are skipped without being unpacked: no total, however small, is reached.
    let not_maps: Vec<i32> = (1..=2_000).map(|id| -id).collect();
    let bytes = shared_record_of(&not_maps, &zeros, MIB);
    let started = std::time::Instant::now();
    let report = maps::import_within(&bytes, 0, |_, _| Ok::<_, Infallible>(())).unwrap();
    assert_eq!(report.written, 0);
    assert_eq!(report.skipped.len(), 2_000);
    assert!(report.skipped.iter().all(|(_, why)| *why == Skip::NotAMapNumber));
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );

    // Map rows whose record unpacks past its header: each fails, and each is charged all the same, so the import
    // stops at the total instead of unpacking 1 MiB per row for every row.
    let ids: Vec<i32> = not_maps.iter().copied().chain(0..2_000).collect();
    let bytes = shared_record_of(&ids, &zeros, MIB);
    let started = std::time::Instant::now();
    let stopped = maps::import_within(&bytes, 10 * MIB, |_, _| Ok::<_, Infallible>(()));
    assert_eq!(stopped.unwrap_err(), maps::ImportError::TooLarge { most: 10 * MIB });
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );

    // The same rows within a total that covers them: each is skipped with its size mismatch.
    let bytes = shared_record_of(&[1, 2], &zeros, MIB);
    let report = maps::import_within(&bytes, 2 * record_cost(&bytes), |_, _| Ok::<_, Infallible>(())).unwrap();
    assert_eq!(
        report.skipped,
        [1, 2].map(|id| (
            id,
            Skip::Entry(EntryError::SizeMismatch {
                expected: MIB,
                found: MIB + 1
            })
        ))
    );
}

/// A zlib stream of `empty` empty stored blocks, then one final stored block holding `payload` (at most 64 KiB): it
/// takes about five bytes per empty block to unpack to `payload` alone.
fn padded_stream(empty: usize, payload: &[u8]) -> Vec<u8> {
    let mut stream = vec![0x78, 0x01];
    for _ in 0..empty {
        // Not final, stored, padded to the byte; a length of 0 and its complement.
        stream.extend_from_slice(&[0x00, 0x00, 0x00, 0xFF, 0xFF]);
    }
    let len = u16::try_from(payload.len()).unwrap();
    stream.push(0x01);
    stream.extend_from_slice(&len.to_le_bytes());
    stream.extend_from_slice(&(!len).to_le_bytes());
    stream.extend_from_slice(payload);
    let (mut a, mut b) = (1u32, 0u32);
    for &byte in payload {
        a = (a + u32::from(byte)) % 65_521;
        b = (b + a) % 65_521;
    }
    stream.extend_from_slice(&((b << 16) | a).to_be_bytes());
    stream
}

/// Council round 3 of Phase 2: the total charged what a record unpacks to, not the stored bytes unpacking reads, so
/// many rows sharing one large stored record that unpacks to almost nothing read it again for every row while being
/// charged a byte each. Each unpacking is charged the bytes it reads too, before it starts.
#[test]
fn rows_sharing_a_large_record_that_unpacks_to_little_stop_at_the_total() {
    const MIB: usize = 1 << 20;
    // About 2 MiB stored, unpacking to one byte.
    let stream = padded_stream(2 * MIB / 5, b"x");
    assert_eq!(miniz_oxide::inflate::decompress_to_vec_zlib(&stream).unwrap(), b"x");
    let ids: Vec<i32> = (0..200).collect();
    let bytes = shared_stream_of(&ids, &stream, 1);
    let cost = record_cost(&bytes);
    assert_eq!(cost, stream.len() + 1);

    let started = std::time::Instant::now();
    let stopped = maps::import_within(&bytes, 16 * MIB, |_, _| Ok::<_, Infallible>(()));
    assert_eq!(stopped.unwrap_err(), maps::ImportError::TooLarge { most: 16 * MIB });
    assert!(
        started.elapsed() < std::time::Duration::from_secs(5),
        "{:?}",
        started.elapsed()
    );

    // Within a total that covers every row, each is read and skipped (one byte is no grid).
    let report = maps::import_within(&bytes, ids.len() * cost, |_, _| Ok::<_, Infallible>(())).unwrap();
    assert_eq!(report.skipped.len(), ids.len());
    assert!(report.skipped.iter().all(|(_, why)| matches!(why, Skip::Grid(_))));
}
