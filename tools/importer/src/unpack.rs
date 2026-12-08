//! `importer unpack`: the files of one of the client's packed archives (`NostaleData/*.NOS`), as the client's own
//! unpacking writes them (`docs/spec/content/import.md` §1).
//!
//! - A text archive (`NSgtdData.NOS`, `NSlangData_<LANG>.NOS`, `NScliData_<LANG>.NOS`): one file per record, named as
//!   the record (`Item.dat`, `_code_uk_Item.txt`, `conststring.dat`), packed text decoded with each row ended by `\r`
//!   ([`TextRecord::unpacked`](crate::text_archive::TextRecord::unpacked)), a stored record as it is.
//! - An `NT Data` archive (`NStcData.NOS`, the maps' grids): one file per entry, named by its number (`1`, `145`),
//!   unpacked.
//!
//! The names may carry a prefix (`uk_`): the constant strings of every language are records named `conststring.dat`,
//! kept apart in `data/client/lang/` as `<lang>_conststring.dat`.

use crate::archive::Archive;
use crate::text_archive::TextArchive;

/// The most bytes unpacking the entries of an `NT Data` archive may read and write in all, each entry charged every
/// time it is unpacked ([`Record::cost`](crate::archive::Record::cost): its stored bytes and its header's size, before
/// unpacking, whether that succeeds or not): several times the client's largest archive. Many rows may share one
/// record, small and highly compressible, or large and unpacking to little.
pub const MAX_TOTAL_UNPACKING: usize = 1 << 30;

/// Whether a record's name may be a file name: printable ASCII, no path separator, not `.` or `..`, not empty.
#[must_use]
pub fn file_name(name: &str) -> bool {
    !name.is_empty()
        && name != "."
        && name != ".."
        && name.bytes().all(|byte| byte.is_ascii_graphic() || byte == b' ')
        && !name.contains(['/', '\\', ':'])
}

/// Unpacks `archive` and hands each file (its name with `prefix`, its bytes) to `write`, in the archive's order.
///
/// # Errors
///
/// A message when the bytes are no archive, a record cannot be decoded or has a name that is no file name, unpacking
/// costs more than [`MAX_TOTAL_UNPACKING`], or `write` fails; what came before was written.
pub fn unpack(
    archive: &[u8],
    prefix: &str,
    write: impl FnMut(&str, &[u8]) -> Result<(), String>,
) -> Result<usize, String> {
    unpack_within(archive, prefix, MAX_TOTAL_UNPACKING, write)
}

/// [`unpack`] with another bound than [`MAX_TOTAL_UNPACKING`] on the bytes unpacking an `NT Data` archive reads and
/// writes in all.
///
/// # Errors
///
/// As [`unpack`], with `most` as the bound.
pub fn unpack_within(
    archive: &[u8],
    prefix: &str,
    most: usize,
    mut write: impl FnMut(&str, &[u8]) -> Result<(), String>,
) -> Result<usize, String> {
    if archive.starts_with(b"NT Data") {
        // The names are the prefix and an entry's number: a prefix that makes them no file name writes nothing.
        if !file_name(&format!("{prefix}0")) {
            return Err(format!("{prefix:?}: the files' names would be no file names"));
        }
        let archive = Archive::parse(archive).map_err(|error| error.to_string())?;
        let mut spent: usize = 0;
        let mut count = 0;
        for entry in archive.entries() {
            let record = entry
                .record()
                .map_err(|error| format!("entry {}: {error}", entry.id()))?;
            // Charged before it is unpacked, for the bytes it reads as well as those it writes.
            spent = spent.saturating_add(record.cost());
            if spent > most {
                return Err(format!(
                    "unpacking its entries reads and writes more than {most} bytes in all"
                ));
            }
            let bytes = record
                .unpack()
                .map_err(|error| format!("entry {}: {error}", entry.id()))?;
            let name = format!("{prefix}{}", entry.id());
            if !file_name(&name) {
                return Err(format!("entry {}: {name:?} is not a file name", entry.id()));
            }
            write(&name, &bytes)?;
            count += 1;
        }
        return Ok(count);
    }
    let archive = TextArchive::parse(archive).map_err(|error| format!("not a client archive: {error}"))?;
    let mut seen = std::collections::BTreeSet::new();
    for record in archive.records() {
        let name = format!("{prefix}{}", record.name());
        if !file_name(&name) {
            return Err(format!("record {}: {name:?} is not a file name", record.id));
        }
        // The client finds the first record of a name; a second one would overwrite its file.
        if !seen.insert(name.to_ascii_lowercase()) {
            return Err(format!("record {}: {name} again", record.id));
        }
        let bytes = record.unpacked().map_err(|error| format!("{name}: {error}"))?;
        write(&name, &bytes)?;
    }
    Ok(archive.records().len())
}
