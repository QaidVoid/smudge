//! Reads malformed variables and scripts of a run without a window.

#![no_main]

use libfuzzer_sys::fuzz_target;

fuzz_target!(|bytes: &[u8]| {
    smudge_platform::fuzz_headless(&String::from_utf8_lossy(bytes));
});
