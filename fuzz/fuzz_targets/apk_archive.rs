//! Reads arbitrary bytes as an APK, as the check of memory pages does.
//!
//! Each file that is listed must have its contents where the entry says.

#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../crates/cargo-smudge/src/android/archive.rs"]
mod archive;

fuzz_target!(|bytes: &[u8]| {
    if let Ok(entries) = archive::entries(bytes) {
        for entry in entries {
            assert!(bytes[entry.offset..].starts_with(entry.data));
        }
    }
});
