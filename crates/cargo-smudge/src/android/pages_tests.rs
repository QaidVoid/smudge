use super::archive::tests::{File, archive};
use super::*;

/// A library with one load segment.
fn library(alignment: u64) -> Vec<u8> {
    let mut bytes = b"\x7fELF\x02\x01\x01".to_vec();
    bytes.resize(16, 0);
    bytes.extend([3, 0, 183, 0, 1, 0, 0, 0]);
    for place in [0u64, 64, 0] {
        bytes.extend(place.to_le_bytes());
    }
    bytes.extend([0, 0, 0, 0, 64, 0, 56, 0, 1, 0, 0, 0, 0, 0, 0, 0]);
    bytes.extend([1, 0, 0, 0, 5, 0, 0, 0]);
    for number in [0, 0, 0, 120, 120, alignment] {
        bytes.extend(number.to_le_bytes());
    }
    bytes
}

/// An APK with two libraries at the start of a page. `change` can move or
/// compress the second one.
fn apk(second: &[u8], change: impl Fn(&mut File)) -> Vec<u8> {
    let first = library(0x4000);
    let names = ["lib/arm64-v8a/libone.so", "lib/arm64-v8a/libtwo.so"];
    let header = 30 + names[0].len();
    let mut files = [&first[..], second].map(|data| File {
        name: "",
        method: 0,
        gap: 0,
        data,
    });
    for (file, name) in files.iter_mut().zip(names) {
        file.name = name;
        file.gap = (0x4000 - header) as u16;
    }
    files[1].gap -= first.len() as u16;
    change(&mut files[1]);
    archive(&files, 0, "")
}

#[test]
fn an_apk_passes_with_every_library_stored_at_a_page() {
    assert_eq!(check_bytes(&apk(&library(0x4000), |_| {})), Ok(()));
    assert_eq!(check_bytes(&apk(&library(0x10000), |_| {})), Ok(()));
}

#[test]
fn a_failure_names_the_library_and_what_helps() {
    let good = library(0x4000);
    let broken = [
        (apk(&good, |two| two.method = 8), "compressed"),
        (apk(&good, |two| two.gap += 0x1000), "at the offset 0x9000"),
        (apk(&good, |two| two.gap += 1), "zipalign -P 16"),
        (
            apk(&library(0x1000), |_| {}),
            "load segment 0 is not aligned",
        ),
        (apk(&library(0x1000), |_| {}), "max-page-size=16384"),
        (apk(&good[..70], |_| {}), "the program headers"),
    ];
    for (bytes, reason) in broken {
        let failure = check_bytes(&bytes).expect_err(reason);
        assert!(failure.contains("lib/arm64-v8a/libtwo.so"), "{failure}");
        assert!(failure.contains(reason), "{failure}");
    }
}

#[test]
fn an_archive_without_a_library_is_not_taken_for_a_good_one() {
    for name in ["classes.dex", "assets/libone.so", "lib/arm64-v8a/notes.txt"] {
        let file = File {
            name,
            method: 8,
            gap: 0,
            data: b"",
        };
        assert!(check_bytes(&archive(&[file], 0, "")).is_err(), "{name}");
    }
}
