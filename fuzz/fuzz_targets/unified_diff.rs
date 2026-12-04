//! Fuzzes unified diff parsing and checks the shape of accepted rows.

#![no_main]

use libfuzzer_sys::fuzz_target;

#[path = "../../crates/smudge-markdown/src/unified_diff.rs"]
mod unified_diff;

use unified_diff::{DiffKind, parse};

fuzz_target!(|data: &[u8]| {
    let patch = String::from_utf8_lossy(data);
    match parse(&patch) {
        Ok(rows) => {
            assert!(rows.len() <= patch.lines().count());
            for row in rows {
                let numbers = (row.old.is_some(), row.new.is_some());
                match row.kind {
                    DiffKind::File | DiffKind::Hunk => {
                        assert_eq!(numbers, (false, false));
                        assert!(!row.no_newline);
                        assert!(!row.text.is_empty());
                    }
                    DiffKind::Context => assert_eq!(numbers, (true, true)),
                    DiffKind::Added => assert_eq!(numbers, (false, true)),
                    DiffKind::Removed => assert_eq!(numbers, (true, false)),
                }
            }
        }
        Err(error) => assert!(!error.to_string().is_empty()),
    }
});
