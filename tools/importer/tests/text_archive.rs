//! The client's text archives and their packed text (`docs/spec/content/import.md` §1), on archives built here, and
//! the rows of the client's unpacked text files.

use crate::support::text_archive;
use importer::gamedata::texts::rows;
use importer::text_archive::{DatError, TextArchive, TextArchiveError, decode, decode_ending, encode};

#[test]
fn plain_runs_are_xor_0x33_and_0xff_ends_a_row() {
    // "AB" as a plain run of 2, a row end, "C" as a run of 1, a row end.
    let packed = [0x02, b'A' ^ 0x33, b'B' ^ 0x33, 0xFF, 0x01, b'C' ^ 0x33, 0xFF];
    assert_eq!(decode(&packed).unwrap(), b"AB\nC\n");
}

#[test]
fn packed_runs_hold_two_characters_per_byte_and_pad_an_odd_run() {
    // A packed run of 5 characters: "12", " -", "." and a padding nibble. Nibbles: 1 ' ', 2 '-', 3 '.', 4..13 '0'..'9',
    // 14 a row end, 0 and 15 nothing.
    let packed = [0x85, 0x56, 0x12, 0x3F];
    assert_eq!(decode(&packed).unwrap(), b"12 -.");
    // Nibble 14 is a row end inside a packed run; 0 adds nothing.
    assert_eq!(decode(&[0x84, 0x5E, 0x06]).unwrap(), b"1\n2");
    // A tab-separated row as the client packs numbers: plain tab, packed digits.
    let row = [0x01, b'\t' ^ 0x33, 0x83, 0x56, 0x70, 0xFF];
    assert_eq!(decode(&row).unwrap(), b"\t123\n");
}

#[test]
fn a_cut_run_is_refused_with_its_offset() {
    assert_eq!(decode(&[0xFF, 0x03, 0x00]), Err(DatError { at: 1 }));
    assert_eq!(decode(&[0x86, 0x55, 0x55]), Err(DatError { at: 0 }));
}

#[test]
fn encoded_rows_decode_back() {
    let rows = b"\tVNUM\t1\t70\n\tNAME\tzts3e\n#====\n";
    assert_eq!(decode(&encode(rows)).unwrap(), rows);
    // A row longer than a run (127 bytes) is split into runs.
    let long = [b"x".repeat(300), b"\n".to_vec()].concat();
    assert_eq!(decode(&encode(&long)).unwrap(), long);
    assert!(encode(b"").is_empty());
}

#[test]
fn records_are_found_by_name_without_case_and_read_as_rows() {
    let bytes = text_archive(&[("Item.dat", b"\tVNUM\t1\n"), ("_code_uk_Item.txt", b"zts1e\tStick\n")]);
    let archive = TextArchive::parse(&bytes).unwrap();
    assert_eq!(archive.records().len(), 2);
    let item = archive.find("item.DAT").unwrap();
    assert_eq!((item.id, item.packed, item.name()), (1, true, "Item.dat".to_owned()));
    // Unpacked as the client writes its files: each row ended by a carriage return.
    assert_eq!(item.unpacked().unwrap(), b"\tVNUM\t1\r");
    assert!(archive.find("Card.dat").is_none());
}

/// A packed run's row-end nibble ends a row as `0xFF` does, in the row end asked for.
#[test]
fn a_packed_row_end_is_the_row_end_asked_for() {
    assert_eq!(decode_ending(&[0x84, 0x5E, 0x06, 0xFF], b'\r').unwrap(), b"1\r2\r");
}

#[test]
fn a_stored_record_is_unpacked_as_it_is_and_read_up_to_its_first_nul_with_its_line_ends_made_lf() {
    let mut bytes = 1_i32.to_le_bytes().to_vec();
    for field in [7_i32, 5] {
        bytes.extend_from_slice(&field.to_le_bytes());
    }
    bytes.extend_from_slice(b"a.lst");
    bytes.extend_from_slice(&0_i32.to_le_bytes());
    let payload = b"one\r\ntwo\rthree\0ignored";
    bytes.extend_from_slice(&i32::try_from(payload.len()).unwrap().to_le_bytes());
    bytes.extend_from_slice(payload);
    let archive = TextArchive::parse(&bytes).unwrap();
    let unpacked = archive.records()[0].unpacked().unwrap();
    assert_eq!(unpacked, payload);
    // `\r\n` is two row ends: the empty row between them is skipped by every reader.
    assert_eq!(rows(&unpacked), b"one\n\ntwo\nthree\n");
    assert_eq!(rows(b"no end"), b"no end\n");
}

#[test]
fn bytes_that_are_not_a_text_archive_are_refused() {
    assert_eq!(
        TextArchive::parse(&[1, 0]).unwrap_err(),
        TextArchiveError::Cut { at: 0 }
    );
    assert_eq!(
        TextArchive::parse(&(-1_i32).to_le_bytes()).unwrap_err(),
        TextArchiveError::BadCount(-1)
    );
    // A record whose name runs past the end.
    let mut bytes = 1_i32.to_le_bytes().to_vec();
    bytes.extend_from_slice(&1_i32.to_le_bytes());
    bytes.extend_from_slice(&40_i32.to_le_bytes());
    bytes.extend_from_slice(b"short");
    assert_eq!(TextArchive::parse(&bytes).unwrap_err(), TextArchiveError::Cut { at: 4 });
    // A negative length.
    let mut bytes = 1_i32.to_le_bytes().to_vec();
    bytes.extend_from_slice(&1_i32.to_le_bytes());
    bytes.extend_from_slice(&(-3_i32).to_le_bytes());
    assert_eq!(
        TextArchive::parse(&bytes).unwrap_err(),
        TextArchiveError::BadLength { at: 8 }
    );
}
