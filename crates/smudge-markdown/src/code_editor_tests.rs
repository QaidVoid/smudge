use smudge_core::reactive::prelude::*;
use smudge_core::style::px;
use smudge_test::Harness;

use super::*;
use crate::highlight::HIGHLIGHTED_LINES;

#[test]
fn a_long_file_is_read_as_far_as_it_shows_and_an_edit_as_far_as_it_reaches() {
    TextSystem::bundled_only().install();
    let source = RwSignal::new("let a = 1; // one\n".repeat(10_000));
    let bound = source.clone();
    let mut harness = Harness::new(400.0, 200.0, 1.0, move || {
        let area = code_editor(bound, "rust").into_area();
        area.height(px(200.0)).autofocus()
    });
    let read = || HIGHLIGHTED_LINES.with(Cell::take);
    read();
    harness.settle();
    assert!((5..30).contains(&read()), "the lines in sight");

    for typed in ["x", "y", "\""] {
        harness.type_text(typed);
        harness.settle();
        assert!(read() <= 25, "no further than what shows");
    }
    harness.press_key(Key::Backspace);
    harness.settle();
    read();
    harness.type_text("z");
    harness.settle();
    assert_eq!(read(), 1, "the parser is as before after the line");
    harness.press_key(Key::Enter);
    harness.settle();
    assert_eq!(read(), 2);
    assert_eq!(source.read(|text| text.lines().count()), 10_001);
}
