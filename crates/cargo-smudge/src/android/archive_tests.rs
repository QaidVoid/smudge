use super::*;

/// A file to put into an archive.
pub(crate) struct File<'a> {
    pub name: &'a str,
    pub method: u16,
    /// Bytes between the local header and the contents.
    pub gap: u16,
    pub data: &'a [u8],
}

/// Writes an archive, whose directory comes after `apart` bytes and holds a
/// `comment` at the end.
pub(crate) fn archive(files: &[File], apart: usize, comment: &str) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut directory = Vec::new();
    for file in files {
        let size = (file.data.len() as u32).to_le_bytes();
        let name = (file.name.len() as u16).to_le_bytes();
        let method = file.method.to_le_bytes();
        directory.extend(b"PK\x01\x02\0\0\0\0\0\0");
        directory.extend(method);
        directory.extend([0; 8]);
        directory.extend([size, size].concat());
        directory.extend([name, [3, 0], [2, 0]].concat());
        directory.extend([0; 8]);
        directory.extend((bytes.len() as u32).to_le_bytes());
        directory.extend(file.name.bytes().chain(*b"extra"));

        bytes.extend(b"PK\x03\x04\0\0\0\0");
        bytes.extend(method);
        bytes.extend([0; 16]);
        bytes.extend([name, file.gap.to_le_bytes()].concat());
        bytes.extend(file.name.bytes());
        bytes.resize(bytes.len() + usize::from(file.gap), 0);
        bytes.extend(file.data);
    }
    bytes.resize(bytes.len() + apart, 7);
    let start = (bytes.len() as u32).to_le_bytes();
    let count = (files.len() as u16).to_le_bytes();
    bytes.extend(&directory);
    bytes.extend(b"PK\x05\x06\0\0\0\0");
    bytes.extend([count, count].concat());
    bytes.extend((directory.len() as u32).to_le_bytes());
    bytes.extend(start);
    bytes.extend((comment.len() as u16).to_le_bytes());
    bytes.extend(comment.bytes());
    bytes
}

const FILES: [File; 3] = [
    File {
        name: "classes.dex",
        method: 8,
        gap: 0,
        data: b"packed",
    },
    File {
        name: "lib/x86_64/liba.so",
        method: 0,
        gap: 9,
        data: b"library",
    },
    File {
        name: "empty",
        method: 0,
        gap: 0,
        data: b"",
    },
];

#[test]
fn every_file_is_listed_with_its_place_and_contents() {
    for (apart, comment) in [
        (0, ""),
        (4096, ""),
        (3, "PK\x05\x06 in a comment of some length"),
    ] {
        let bytes = archive(&FILES, apart, comment);
        let entries = entries(&bytes).expect("an archive");
        assert_eq!(entries.len(), FILES.len());
        for (entry, file) in entries.iter().zip(&FILES) {
            assert_eq!((entry.name.as_str(), entry.data), (file.name, file.data));
            assert_eq!(entry.stored, file.method == 0);
            assert!(bytes[entry.offset..].starts_with(file.data));
        }
        assert_eq!(entries[1].offset, 41 + 6 + 30 + 18 + 9);
    }
}

#[test]
fn an_archive_that_is_cut_off_or_damaged_is_an_error() {
    let whole = archive(&FILES, 0, "");
    for length in 0..whole.len() {
        assert!(entries(&whole[..length]).is_err(), "{length}");
        assert!(entries(&whole[whole.len() - length..]).is_err(), "{length}");
    }
    let end = whole.len() - 22;
    for (place, byte) in [(end + 10, 4), (end + 16, 0), (end + 19, 255)] {
        let mut bytes = whole.clone();
        bytes[place] = byte;
        assert!(entries(&bytes).is_err(), "{place}");
    }
}
