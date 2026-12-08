//! Synthetic client archives and scratch folders.

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};

/// An entry of a synthetic archive.
pub struct Entry<'a> {
    pub id: i32,
    pub payload: &'a [u8],
    /// Stored as a zlib stream.
    pub packed: bool,
}

/// An `NT Data` archive of the entries, laid out as the client's (`docs/spec/world/maps.md` §2).
pub fn archive(entries: &[Entry<'_>]) -> Vec<u8> {
    let mut bytes = b"NT Data 10\0\0\0\0\0\0".to_vec();
    bytes.extend_from_slice(&i32::try_from(entries.len()).unwrap().to_le_bytes());
    bytes.push(0);
    let mut offset = bytes.len() + entries.len() * 8;
    let mut records = Vec::new();
    for entry in entries {
        let stored = if entry.packed {
            miniz_oxide::deflate::compress_to_vec_zlib(entry.payload, 6)
        } else {
            entry.payload.to_vec()
        };
        bytes.extend_from_slice(&entry.id.to_le_bytes());
        bytes.extend_from_slice(&u32::try_from(offset).unwrap().to_le_bytes());
        let mut record = 0x0102_0304_u32.to_le_bytes().to_vec();
        record.extend_from_slice(&u32::try_from(entry.payload.len()).unwrap().to_le_bytes());
        record.extend_from_slice(&u32::try_from(stored.len()).unwrap().to_le_bytes());
        record.push(u8::from(entry.packed));
        record.extend_from_slice(&stored);
        offset += record.len();
        records.extend_from_slice(&record);
    }
    bytes.extend_from_slice(&records);
    bytes
}

/// A client text archive of `(name, rows)` records, each packed (`importer::text_archive::encode`), with the client's
/// date trailer.
pub fn text_archive(records: &[(&str, &[u8])]) -> Vec<u8> {
    let mut bytes = i32::try_from(records.len()).unwrap().to_le_bytes().to_vec();
    for (index, (name, rows)) in records.iter().enumerate() {
        let payload = importer::text_archive::encode(rows);
        bytes.extend_from_slice(&i32::try_from(index + 1).unwrap().to_le_bytes());
        bytes.extend_from_slice(&i32::try_from(name.len()).unwrap().to_le_bytes());
        bytes.extend_from_slice(name.as_bytes());
        bytes.extend_from_slice(&1_i32.to_le_bytes());
        bytes.extend_from_slice(&i32::try_from(payload.len()).unwrap().to_le_bytes());
        bytes.extend_from_slice(&payload);
    }
    bytes.extend_from_slice(&46_353.6_f64.to_le_bytes());
    bytes.extend_from_slice(&[0xEE, 0x3E, 0x32, 0x01]);
    bytes
}

/// The offset of the first record of an archive of `count` entries.
pub fn first_record(count: usize) -> usize {
    0x15 + count * 8
}

/// A grid file of a drawing.
pub fn grid(drawing: &str) -> Vec<u8> {
    content::Grid::from_text(drawing).unwrap().to_bytes()
}

/// Every file under `dir` (hidden ones too), by path relative to it, with its bytes: a folder compared before and after
/// a command that must leave it as it was.
pub fn snapshot(dir: &Path) -> BTreeMap<String, Vec<u8>> {
    fn walk(top: &Path, relative: &Path, out: &mut BTreeMap<String, Vec<u8>>) {
        for entry in fs::read_dir(top.join(relative)).unwrap() {
            let entry = entry.unwrap();
            let path = relative.join(entry.file_name());
            if entry.file_type().unwrap().is_dir() {
                walk(top, &path, out);
            } else {
                out.insert(path.to_string_lossy().into_owned(), fs::read(entry.path()).unwrap());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, Path::new(""), &mut out);
    out
}

/// A folder of its own under the system's temporary folder, removed when dropped.
pub struct Scratch {
    root: PathBuf,
}

impl Scratch {
    pub fn new(name: &str) -> Self {
        let root = std::env::temp_dir().join(format!("nosvibe-importer-{}-{name}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(&root).unwrap();
        Self { root }
    }

    pub fn path(&self, relative: &str) -> PathBuf {
        self.root.join(relative)
    }

    pub fn write(&self, relative: &str, bytes: impl AsRef<[u8]>) {
        let path = self.path(relative);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, bytes).unwrap();
    }

    /// Copies a folder (files only, one level of subfolders) under the scratch folder.
    pub fn copy(&self, from: &Path, to: &str) {
        for entry in fs::read_dir(from).unwrap() {
            let entry = entry.unwrap();
            let name = entry.file_name().into_string().unwrap();
            if entry.file_type().unwrap().is_dir() {
                self.copy(&entry.path(), &format!("{to}/{name}"));
            } else {
                self.write(&format!("{to}/{name}"), fs::read(entry.path()).unwrap());
            }
        }
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.root);
    }
}

/// The paths whose bytes differ between two snapshots (added, removed or changed): empty when the folder is unchanged.
pub fn changed(before: &BTreeMap<String, Vec<u8>>, after: &BTreeMap<String, Vec<u8>>) -> Vec<String> {
    let paths: std::collections::BTreeSet<&String> = before
        .keys()
        .chain(after.keys())
        .filter(|path| before.get(*path) != after.get(*path))
        .collect();
    paths.into_iter().cloned().collect()
}

/// The client's data files (`client/dat/<name>`) of `(name, rows)`, each row ended by a carriage return as the
/// client's unpacked files are.
pub fn data_files(scratch: &Scratch, files: &[(&str, &[u8])]) {
    for (name, rows) in files {
        let bytes: Vec<u8> = rows
            .iter()
            .map(|&byte| if byte == b'\n' { b'\r' } else { byte })
            .collect();
        scratch.write(&format!("client/dat/{name}"), bytes);
    }
}
