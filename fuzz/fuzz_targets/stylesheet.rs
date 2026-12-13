//! Exercises malformed stylesheet text and bounded caller-provided imports.

#![no_main]

use libfuzzer_sys::fuzz_target;
use smudge_core::stylesheet::Stylesheet;

fuzz_target!(|bytes: &[u8]| {
    let text = String::from_utf8_lossy(bytes);
    let sheet = Stylesheet::parse("fuzz.css", &text);
    assert!(
        sheet
            .diagnostics()
            .iter()
            .all(|d| d.line > 0 && d.column > 0)
    );
    let split = text.find('\n').map(|index| index + 1).unwrap_or(text.len());
    let (root, imported) = text.split_at(split);
    let sheet = Stylesheet::parse_with_imports("root", root, &mut |_, _| {
        Ok(("imported".to_owned(), imported.to_owned()))
    });
    assert!(
        sheet
            .diagnostics()
            .iter()
            .all(|d| d.line > 0 && d.column > 0)
    );
});
