//! Exercises malformed selectors and scripts, and reads each selector back.

#![no_main]

use libfuzzer_sys::fuzz_target;
use smudge_core::selector::{Script, Selector};

fuzz_target!(|bytes: &[u8]| {
    let text = String::from_utf8_lossy(bytes);
    if let Ok(selector) = Selector::parse(&text) {
        assert_eq!(Selector::parse(&selector.to_string()), Ok(selector));
    }
    let _ = Script::parse(&text);
});
