//! Fuzzes the library's text fields as an input method edits them.
//!
//! Every input decodes into steps on a field in a real app: edits a phone's
//! keyboard makes, edits that do not fit, old keys, preedits, commits, typed
//! keys, writes from the app, undo and changes of the focus, on a plain and a
//! sensitive field, of one line and of many. After each step the field has
//! to hold what a model of it holds, and every change has to be reported.

#![no_main]

use libfuzzer_sys::fuzz_target;
use smudge_text::TextSystem;

#[path = "../../crates/smudge-text/tests/editor_model/mod.rs"]
mod editor_model;

unsafe extern "C" {
    fn __lsan_disable();
    fn __lsan_enable();
}

/// Installs the fonts and shows a field, out of sight of the leak check,
/// because the library keeps two signals for the fonts of a thread for good.
fn install_fonts() {
    // SAFETY: The leak checker is linked into every fuzz target, and its two
    // calls come in a pair on this thread.
    unsafe { __lsan_disable() };
    TextSystem::bundled_only().install();
    editor_model::run(&[]);
    // SAFETY: As above.
    unsafe { __lsan_enable() };
}

fuzz_target!(init: install_fonts(), |data: &[u8]| editor_model::run(data));
