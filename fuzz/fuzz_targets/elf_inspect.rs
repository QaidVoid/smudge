//! Reads arbitrary bytes as an ELF file, as the inspection of native
//! libraries does.
//!
//! Most inputs get a valid start for one of the classes and byte orders, so
//! that they reach the program headers. A file that is read must say of its
//! load segments only what lies inside it, and a report must take no more
//! names from the file than its bytes can hold.

#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../crates/cargo-smudge/src/inspect.rs"]
mod inspect;

use inspect::{Binary, Library};

fuzz_target!(|bytes: &[u8]| {
    check(bytes);
    if let Some((&choice, rest)) = bytes.split_first() {
        let start = [0x7f, b'E', b'L', b'F', 1 + (choice & 1), 1 + (choice >> 1 & 1), 1];
        let mut bytes = rest.to_vec();
        if let Some(place) = bytes.get_mut(..start.len()) {
            place.copy_from_slice(&start);
        }
        check(&bytes);
    }
});

fn check(bytes: &[u8]) {
    match Binary::read(bytes) {
        Ok(binary) => {
            assert!(Library::read(bytes).is_ok());
            assert!(binary.needed.len() <= bytes.len() / 8);
            for name in &binary.embedded {
                assert!(name.starts_with(b"lib"));
            }
            assert!(!binary.to_string().is_empty());
        }
        Err(problem) => assert!(!problem.is_empty()),
    }
    match Library::read(bytes) {
        Ok(library) => {
            assert_eq!(library.is_64, bytes[4] == 2);
            let _ = library.check_pages();
            for load in &library.loads {
                assert!(load.offset + load.file_size <= bytes.len() as u64);
            }
        }
        Err(problem) => assert!(!problem.is_empty()),
    }
}
